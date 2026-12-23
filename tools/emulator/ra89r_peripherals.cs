// RA89R (PY32F403) peripheral models for Renode.  See docs/ra89r_emulator.md.
// Only what the firmware needs to run: no timing, no electrical behaviour.
using System;
using System.Collections.Generic;
using System.IO;
using Antmicro.Renode.Core;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    // A block of registers that reads back what was written.
    public abstract class PY32_Registers : IDoubleWordPeripheral, IKnownSize
    {
        public long Size { get { return 0x400; } }

        public virtual void Reset() { Array.Clear(regs, 0, regs.Length); }

        public virtual uint ReadDoubleWord(long offset) { return regs[offset / 4]; }

        public virtual void WriteDoubleWord(long offset, uint value) { regs[offset / 4] = value; }

        protected readonly uint[] regs = new uint[0x100];
    }

    // Every oscillator and PLL is ready as soon as it is switched on.
    [AllowedTranslations(AllowedTranslation.ByteToDoubleWord | AllowedTranslation.WordToDoubleWord)]
    public class PY32_RCC : PY32_Registers
    {
        public PY32_RCC() { Reset(); }

        public override void Reset()
        {
            base.Reset();
            regs[0x00 / 4] = 1u;             // CR: HSION
            regs[0x24 / 4] = 1u << 27;       // CSR: power-on reset
        }

        public override uint ReadDoubleWord(long offset)
        {
            var value = regs[offset / 4];
            if(offset == 0x00)               // CR: xxxRDY follows xxxON
            {
                value &= ~((1u << 1) | (1u << 17) | (1u << 25));
                value |= (value & ((1u << 0) | (1u << 16) | (1u << 24))) << 1;
            }
            else if(offset == 0x04)          // CFGR: SWS follows SW
            {
                value = (value & ~0xCu) | ((value & 0x3u) << 2);
            }
            return value;
        }
    }

    // STM32F4-style port with BRR.  An undriven input reads its "external" level,
    // which a connected chip model drives through OnGPIO().  Output pins are
    // forwarded to whatever the platform file connects them to.
    [AllowedTranslations(AllowedTranslation.ByteToDoubleWord | AllowedTranslation.WordToDoubleWord)]
    public class PY32_GPIO : PY32_Registers, IGPIOReceiver, INumberedGPIOOutput
    {
        public PY32_GPIO()
        {
            var pins = new Dictionary<int, IGPIO>();
            for(var i = 0; i < 16; i++)
            {
                pins[i] = new GPIO();
            }
            Connections = pins;
            Reset();
        }

        public IReadOnlyDictionary<int, IGPIO> Connections { get; private set; }

        public override void Reset()
        {
            base.Reset();
            external = 0xFFFF;
        }

        public void OnGPIO(int number, bool value)
        {
            external = value ? external | (1u << number) : external & ~(1u << number);
        }

        public override uint ReadDoubleWord(long offset)
        {
            if(offset == 0x10)               // IDR
            {
                var outputs = OutputMask();
                return (regs[0x14 / 4] & outputs) | (external & ~outputs);
            }
            return regs[offset / 4];
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            if(offset == 0x18)               // BSRR: set wins over reset
            {
                regs[0x14 / 4] = (regs[0x14 / 4] & ~(value >> 16)) | (value & 0xFFFF);
            }
            else if(offset == 0x28)          // BRR
            {
                regs[0x14 / 4] &= ~(value & 0xFFFF);
            }
            else
            {
                regs[offset / 4] = value;
            }
            if(offset == 0x00 || offset == 0x14 || offset == 0x18 || offset == 0x28)
            {
                Drive();
            }
        }

        private uint OutputMask()
        {
            uint mask = 0;
            for(var pin = 0; pin < 16; pin++)
            {
                if(((regs[0] >> (2 * pin)) & 3u) == 1u)
                {
                    mask |= 1u << pin;
                }
            }
            return mask;
        }

        private void Drive()
        {
            var outputs = OutputMask();
            var levels = (regs[0x14 / 4] & outputs) | (0xFFFFu & ~outputs);
            for(var pin = 0; pin < 16; pin++)
            {
                Connections[pin].Set((levels & (1u << pin)) != 0);
            }
        }

        private uint external;
    }

    // ADC1: calibration bits clear themselves.
    public class PY32_ADC : PY32_Registers
    {
        public override void WriteDoubleWord(long offset, uint value)
        {
            if(offset == 0x08)               // CR2: CAL, RSTCAL
            {
                value &= ~((1u << 2) | (1u << 3));
            }
            base.WriteDoubleWord(offset, value);
        }
    }

    // DMA1.  Only channel 1 (the keypad's ADC scan) moves data: it fills its
    // buffer with idle keypad levels and a battery reading, and CNDTR counts
    // down on each read so "is the scan running" succeeds.
    public class PY32_DMA : PY32_Registers
    {
        public PY32_DMA(IMachine machine) { sysbus = machine.GetSystemBus(this); }

        public override uint ReadDoubleWord(long offset)
        {
            if(offset == 0x0C && (regs[0x08 / 4] & 1u) != 0)
            {
                reads++;
                return 6u - (reads % 6u);
            }
            return regs[offset / 4];
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            base.WriteDoubleWord(offset, value);
            if(offset == 0x08 && (value & 1u) != 0)
            {
                Fill();
            }
        }

        private void Fill()
        {
            var target = regs[0x14 / 4];     // CMAR
            // ranks: PA2 PA3 PA6 PA7 PB0 (keys, idle high), PB1 (pack sense)
            var samples = new uint[] { 0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xC30 };
            for(var i = 0; i < samples.Length; i++)
            {
                sysbus.WriteDoubleWord(target + (uint)(4 * i), samples[i]);
            }
        }

        private uint reads;
        private readonly IBusController sysbus;
    }

    // Peripherals the firmware configures but never waits on.
    [AllowedTranslations(AllowedTranslation.ByteToDoubleWord | AllowedTranslation.WordToDoubleWord)]
    public class PY32_Storage : PY32_Registers
    {
    }

    // The PY25Q16 "EEPROM": 2 MB SPI NOR, mode 0, bit-banged by the firmware.
    // Inputs: 0 = CS, 1 = SCK, 2 = MOSI.  Output MISO.  Erase and program are
    // instantaneous, so the status register never reports busy.
    public class PY32_SPIFlash : IDoubleWordPeripheral, IKnownSize, IGPIOReceiver
    {
        public PY32_SPIFlash()
        {
            MISO = new GPIO();
            for(var i = 0; i < memory.Length; i++)
            {
                memory[i] = 0xFF;
            }
            Reset();
        }

        public GPIO MISO { get; private set; }

        // Monitor commands.  The bus window below is only there to name this object.
        public void Load(string path)
        {
            var data = File.ReadAllBytes(path);
            Array.Copy(data, memory, Math.Min(data.Length, memory.Length));
        }

        public void Save(string path) { File.WriteAllBytes(path, memory); }

        public long Size { get { return 4; } }
        public uint ReadDoubleWord(long offset) { return 0; }
        public void WriteDoubleWord(long offset, uint value) { }

        public void Reset()
        {
            selected = false;
            clock = false;
            writeEnabled = false;
        }

        public void OnGPIO(int number, bool value)
        {
            if(number == 0)
            {
                Select(!value);
            }
            else if(number == 1)
            {
                if(value && !clock && selected)
                {
                    Clock();
                }
                clock = value;
            }
            else
            {
                mosi = value;
            }
        }

        private void Select(bool value)
        {
            if(value == selected)
            {
                return;
            }
            selected = value;
            if(selected)
            {
                received = 0;
                bits = 0;
                input = 0;
                output = 0xFF;
            }
            else if(received > 0 && (command == 0x02 || command == 0x20))
            {
                writeEnabled = false;
            }
        }

        private void Clock()
        {
            MISO.Set((output & 0x80) != 0);
            output = (byte)(output << 1);
            input = (byte)((input << 1) | (mosi ? 1 : 0));
            if(++bits == 8)
            {
                bits = 0;
                output = Byte(input);
            }
        }

        // Takes byte number "received" of this transaction, returns the next reply.
        private byte Byte(byte value)
        {
            var index = received++;
            if(index == 0)
            {
                command = value;
                address = 0;
                switch(command)
                {
                case 0x06: writeEnabled = true; return 0xFF;
                case 0x04: writeEnabled = false; return 0xFF;
                case 0x05: return (byte)(writeEnabled ? 2 : 0);
                case 0x9F: return 0x85;
                case 0x02: case 0x03: case 0x20: case 0x90: return 0xFF;
                default:
                    this.Log(LogLevel.Warning, "unknown SPI flash command 0x{0:X2}", command);
                    return 0xFF;
                }
            }
            if(command == 0x9F)
            {
                return index == 1 ? (byte)0x20 : index == 2 ? (byte)0x15 : (byte)0xFF;
            }
            if(command == 0x05)
            {
                return (byte)(writeEnabled ? 2 : 0);
            }
            if(index <= 3)
            {
                address = (address << 8) | value;
                if(index < 3)
                {
                    return 0xFF;
                }
                address &= (uint)memory.Length - 1;
                if(command == 0x20 && writeEnabled)
                {
                    var sector = (int)(address & ~0xFFFu);
                    for(var i = 0; i < 0x1000; i++)
                    {
                        memory[sector + i] = 0xFF;
                    }
                }
                return command == 0x03 ? memory[address] : command == 0x90 ? (byte)0x85 : (byte)0xFF;
            }
            if(command == 0x03)
            {
                address = (address + 1) & ((uint)memory.Length - 1);
                return memory[address];
            }
            if(command == 0x02 && writeEnabled)
            {
                memory[address] &= value;    // programming only clears bits
                address = (address & ~0xFFu) | ((address + 1) & 0xFF);
            }
            return command == 0x90 ? (byte)0x14 : (byte)0xFF;
        }

        private bool selected;
        private bool clock;
        private bool mosi;
        private bool writeEnabled;
        private int bits;
        private int received;
        private byte input;
        private byte output;
        private byte command;
        private uint address;
        private readonly byte[] memory = new byte[0x200000];
    }

    // BK4829 + BK4815 on their shared 3-wire bus: two register files, no radio.
    // A register reads back what was last written (0 until then), except what
    // was set from the monitor with SetRegister.
    // Inputs: 0 = BK4829 select, 1 = BK4815 select, 2 = SCL, 3 = SDA.
    public class PY32_BKBus : IDoubleWordPeripheral, IKnownSize, IGPIOReceiver
    {
        public PY32_BKBus()
        {
            SDA = new GPIO();
            Reset();
        }

        public GPIO SDA { get; private set; }

        public long Size { get { return 4; } }
        public uint ReadDoubleWord(long offset) { return 0; }
        public void WriteDoubleWord(long offset, uint value) { }

        public void Reset()
        {
            chip = -1;
            clock = false;
            Array.Clear(registers, 0, registers.Length);
        }

        // Monitor commands.  Chip is 4829 or 4815.
        public void SetRegister(int name, int register, int value)
        {
            registers[name == 4815 ? 1 : 0, register & 0x7F] = (ushort)value;
        }

        public ushort GetRegister(int name, int register)
        {
            return registers[name == 4815 ? 1 : 0, register & 0x7F];
        }

        public void TraceTo(string path)
        {
            trace = new StreamWriter(path) { AutoFlush = true };
        }

        public void OnGPIO(int number, bool value)
        {
            if(number <= 1)
            {
                if(!value)
                {
                    chip = number;
                    bits = 0;
                    shift = 0;
                    reading = false;
                    addressed = false;
                }
                else if(chip == number)
                {
                    chip = -1;
                }
            }
            else if(number == 2)
            {
                if(value && !clock && chip >= 0)
                {
                    Clock();
                }
                clock = value;
            }
            else
            {
                data = value;
            }
        }

        private void Clock()
        {
            if(reading)
            {
                Shift();
                return;
            }
            shift = (shift << 1) | (data ? 1u : 0u);
            bits++;
            if(!addressed && bits == 8)
            {
                // BK4829: R/W in bit 7.  BK4815: R/W in bit 0.
                var read = chip == 0 ? (shift & 0x80) != 0 : (shift & 1) != 0;
                register = (int)(chip == 0 ? shift & 0x7F : (shift >> 1) & 0x7F);
                addressed = true;
                bits = 0;
                shift = 0;
                if(read)
                {
                    reading = true;
                    output = registers[chip, register];
                    Shift();
                }
            }
            else if(addressed && bits == 16)
            {
                registers[chip, register] = (ushort)shift;
                if(trace != null)
                {
                    trace.WriteLine("{0} {1:X2} {2:X4}", chip == 0 ? "BK4829" : "BK4815",
                                    register, shift);
                }
                register = (register + 1) & 0x7F;    // burst write
                bits = 0;
                shift = 0;
            }
        }

        private void Shift()
        {
            SDA.Set((output & 0x8000) != 0);
            output = (ushort)(output << 1);
        }

        private int chip;
        private bool clock;
        private bool data;
        private bool reading;
        private bool addressed;
        private int bits;
        private int register;
        private uint shift;
        private ushort output;
        private StreamWriter trace;
        private readonly ushort[,] registers = new ushort[2, 0x80];
    }
}
