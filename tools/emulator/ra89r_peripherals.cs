// RA89R (PY32F403) peripheral models for Renode.  See docs/ra89r_emulator.md.
// Only what the firmware needs to run: no timing, no electrical behaviour.
using System;
using System.Collections.Generic;
using System.IO;
using Antmicro.Renode.Core;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;
using Antmicro.Renode.Peripherals.Timers;
using Antmicro.Renode.Time;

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
            else if(offset == 0x20 || offset == 0x24)   // BDCR/CSR: LSE, LSI
            {
                value = (value & ~2u) | ((value & 1u) << 1);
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

    // DMA1, two uses only.  A channel reading the ADC (the keypad scan) has its
    // buffer filled with the keypad levels and a battery reading, and CNDTR
    // counts down on each read so "is the scan running" succeeds.  A channel
    // aimed at a USART data register sends its bytes and raises
    // transfer-complete.
    public class PY32_DMA : PY32_Registers, INumberedGPIOOutput
    {
        public PY32_DMA(IMachine machine)
        {
            this.machine = machine;
            sysbus = machine.GetSystemBus(this);
            var lines = new Dictionary<int, IGPIO>();
            for(var i = 0; i < 7; i++)
            {
                lines[i] = new GPIO();
            }
            Connections = lines;
        }

        public IReadOnlyDictionary<int, IGPIO> Connections { get; private set; }

        public override uint ReadDoubleWord(long offset)
        {
            var n = Channel(offset, 0x0C);
            if(n >= 0 && Scans(n))
            {
                reads++;
                var length = lengths[n];
                return length - (reads % length);
            }
            return regs[offset / 4];
        }

        // Which channel has its register at this offset (first is channel 1's).
        private int Channel(long offset, long first)
        {
            var n = (offset - first) / 0x14;
            return offset >= first && n < 7 && (offset - first) % 0x14 == 0 ? (int)n : -1;
        }

        // Enabled and reading the ADC: the request can be routed to any channel.
        private bool Scans(int n)
        {
            var block = (0x08 + 0x14 * n) / 4;           // CCR CNDTR CPAR CMAR
            return (regs[block] & 1u) != 0 && regs[block + 2] == 0x4001244C;
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            if(offset == 0x04)               // IFCR clears ISR; CGIF all four
            {
                for(var channel = 0; channel < 7; channel++)
                {
                    if((value & (1u << (4 * channel))) != 0)
                    {
                        value |= 0xFu << (4 * channel);
                    }
                }
                regs[0] &= ~value;
                UpdateInterrupts();
                return;
            }
            var was = regs[offset / 4];
            base.WriteDoubleWord(offset, value);
            var n = Channel(offset, 0x08);
            if(n < 0)
            {
                return;
            }
            if((value & 1u) != 0 && (was & 1u) == 0)
            {
                // our firmware keeps one round of the scan, the stock eight
                lengths[n] = Math.Max(regs[(0x0C + 0x14 * n) / 4], 1u);
                if(Scans(n))
                {
                    Fill(n);
                }
                else if((value & 0x10u) != 0)
                {
                    // Later, not now: the driver clears the USART's TC flag
                    // after it enables the channel.
                    machine.ScheduleAction(TimeInterval.FromMicroseconds(500), _ => Send(n));
                }
            }
            UpdateInterrupts();
        }

        private void Send(int n)
        {
            var block = (0x08 + 0x14 * n) / 4;           // CCR CNDTR CPAR CMAR
            var target = regs[block + 2];
            if((regs[block] & 1u) == 0 ||
               (target != 0x40013804 && target != 0x40004404 && target != 0x40004804))
            {
                return;
            }
            for(var i = 0u; i < regs[block + 1]; i++)
            {
                sysbus.WriteDoubleWord(target, sysbus.ReadByte(regs[block + 3] + i));
            }
            regs[block + 1] = 0;
            regs[0] |= 3u << (4 * n);                    // GIF, TCIF
            UpdateInterrupts();
        }

        private void UpdateInterrupts()
        {
            for(var n = 0; n < 7; n++)
            {
                var done = (regs[0] & (2u << (4 * n))) != 0;
                Connections[n].Set(done && (regs[(0x08 + 0x14 * n) / 4] & 2u) != 0);
            }
        }

        // A new conversion result for one rank of the keypad scan.
        public void SetSample(int rank, uint value)
        {
            samples[rank] = value;
            for(var n = 0; n < 7; n++)
            {
                if(Scans(n))
                {
                    Fill(n);
                }
            }
        }

        private void Fill(int n)
        {
            var target = regs[(0x14 + 0x14 * n) / 4];    // CMAR
            for(var i = 0u; i < lengths[n]; i++)
            {
                sysbus.WriteDoubleWord(target + 4 * i, samples[i % (uint)samples.Length]);
            }
        }

        // ranks: PA2 PA3 PA6 PA7 PB0 (keys, idle high), PB1 (pack sense)
        private readonly uint[] samples = { 0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xFFF, 0xC30 };
        private uint reads;
        private readonly uint[] lengths = new uint[7];
        private readonly IMachine machine;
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

        // One whole byte from the hardware SPI: returns what the chip shifts
        // out during it.
        public byte Transfer(byte value)
        {
            if(!selected)
            {
                return 0xFF;
            }
            var reply = output;
            output = Byte(value);
            return reply;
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
                case 0x02: case 0x03: case 0x0B: case 0x20: case 0x90: return 0xFF;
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
            if(command == 0x0B && index == 4)
            {
                return memory[address];      // fast read: one dummy byte first
            }
            if(command == 0x03 || command == 0x0B)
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
                    // register 0 reads as the device id (docs/ra89r_bk4829.md, bk4815.md)
                    output = register != 0 ? registers[chip, register]
                                           : chip == 0 ? (ushort)0x4829 : (ushort)0x4816;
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

    // What the user sees and touches: the ST7565 panel, the keys and the LEDs.
    // Inputs: 0 = CS, 1 = SCK, 2 = DC, 3 = RST, 4 = SDA, 5 = red, 6 = green.
    // Output PTT2 is the one key that is not on the ADC ladder.
    //
    // Keys come from a file that is appended to, one "down NAME" or "up NAME"
    // per line.  The panel is written to a frame file when it changes: 8 pages
    // of 128 bytes (bit 0 on top), then one byte of LEDs (1 red, 2 green).
    public class PY32_FrontPanel : IDoubleWordPeripheral, IKnownSize, IGPIOReceiver
    {
        public PY32_FrontPanel(IMachine machine, PY32_DMA dma)
        {
            this.dma = dma;
            PTT2 = new GPIO();
            // every 20 ms of the radio's time
            timer = new LimitTimer(machine.ClockSource, 1000000, this, "panel",
                                   limit: 20000, direction: Direction.Ascending,
                                   enabled: true, eventEnabled: true);
            timer.LimitReached += Tick;
            Reset();
        }

        public GPIO PTT2 { get; private set; }

        public long Size { get { return 4; } }
        public uint ReadDoubleWord(long offset) { return 0; }
        public void WriteDoubleWord(long offset, uint value) { }

        public void Reset()
        {
            Array.Clear(ram, 0, ram.Length);
            page = column = argument = 0;
            on = inverse = false;
            dirty = true;
        }

        // Monitor commands.
        public void Connect(string keyFile, string frameFile)
        {
            keys = keyFile;
            frame = frameFile;
            // a new signal is low, which the radio would read as PTT2 held
            PTT2.Set(false);
            PTT2.Set(true);
        }

        public void Tap(string name)
        {
            pending.Enqueue(Tuple.Create(true, name));
            pending.Enqueue(Tuple.Create(false, name));
        }

        public void OnGPIO(int number, bool value)
        {
            switch(number)
            {
            case 0:
                if(value != cs) { bits = 0; }
                cs = value;
                break;
            case 1:
                if(value && !sck && !cs)
                {
                    shift = (byte)((shift << 1) | (sda ? 1 : 0));
                    if(++bits == 8)
                    {
                        bits = 0;
                        if(dc) { Data(shift); } else { Command(shift); }
                    }
                }
                sck = value;
                break;
            case 2: dc = value; break;
            case 3: if(!value) { Reset(); } break;
            case 4: sda = value; break;
            case 5: red = value; dirty = true; break;
            case 6: green = value; dirty = true; break;
            }
        }

        private void Command(byte c)
        {
            if(argument != 0)                     // second byte of 0x81 / 0xF8
            {
                argument = 0;
                return;
            }
            if((c & 0xF0) == 0xB0) { page = c & 0x0F; }
            else if((c & 0xF0) == 0x10) { column = (column & 0x0F) | ((c & 0x0F) << 4); }
            else if((c & 0xF0) == 0x00) { column = (column & 0xF0) | c; }
            else if(c == 0x81 || c == 0xF8) { argument = c; }
            else if(c == 0xA6 || c == 0xA7) { inverse = c == 0xA7; dirty = true; }
            else if(c == 0xAE || c == 0xAF) { on = c == 0xAF; dirty = true; }
        }

        private void Data(byte d)
        {
            if(page < 8 && column < 132)
            {
                dirty |= ram[page, column] != d;
                ram[page, column++] = d;
            }
        }

        private void Tick()
        {
            if(keys != null)
            {
                ReadKeys();
            }
            ApplyKey();
            if(frame != null && dirty)
            {
                dirty = false;
                WriteFrame();
            }
        }

        private void ReadKeys()
        {
            if(!File.Exists(keys))
            {
                return;
            }
            using(var stream = new FileStream(keys, FileMode.Open, FileAccess.Read,
                                              FileShare.ReadWrite))
            {
                if(stream.Length <= consumed)
                {
                    return;
                }
                stream.Position = consumed;
                var text = new StreamReader(stream).ReadToEnd();
                var end = text.LastIndexOf('\n');
                if(end < 0)
                {
                    return;
                }
                consumed += end + 1;              // ASCII only
                foreach(var line in text.Substring(0, end).Split('\n'))
                {
                    var words = line.Split(' ');
                    if(words.Length == 2)
                    {
                        pending.Enqueue(Tuple.Create(words[0] == "down", words[1]));
                    }
                }
            }
        }

        // At most one change per 200 ms, so a quick click still gets past the
        // firmware's debounce and the key beep, which blocks its main loop.
        private void ApplyKey()
        {
            if(wait > 0)
            {
                wait--;
                return;
            }
            if(pending.Count == 0)
            {
                return;
            }
            var change = pending.Dequeue();
            var down = change.Item1;
            if(change.Item2 == "PTT2")
            {
                PTT2.Set(!down);
            }
            else
            {
                Tuple<int, uint> key;
                if(!Keys.TryGetValue(change.Item2, out key))
                {
                    this.Log(LogLevel.Warning, "unknown key {0}", change.Item2);
                    return;
                }
                dma.SetSample(key.Item1, down ? key.Item2 : 0xFFF);
            }
            wait = 9;
        }

        private void WriteFrame()
        {
            var data = new byte[8 * 128 + 1];
            for(var p = 0; p < 8; p++)
            {
                for(var x = 0; x < 128; x++)
                {
                    // the glass starts at controller column 4
                    var value = ram[p, x + 4];
                    data[p * 128 + x] = !on ? (byte)0 : inverse ? (byte)~value : value;
                }
            }
            data[8 * 128] = (byte)((red ? 1 : 0) | (green ? 2 : 0));
            File.WriteAllBytes(frame + ".tmp", data);
            File.Move(frame + ".tmp", frame, true);
        }

        // name -> (scan rank, level in the middle of the key's ADC window);
        // the windows are driver/keypad.c's
        private static readonly Dictionary<string, Tuple<int, uint>> Keys =
            new Dictionary<string, Tuple<int, uint>>
        {
            { "PTT", Tuple.Create(0, 0x03Eu) }, { "SIDE1", Tuple.Create(0, 0x526u) },
            { "SIDE2", Tuple.Create(0, 0x7CAu) },
            { "9", Tuple.Create(1, 0x03Eu) }, { "F", Tuple.Create(1, 0x400u) },
            { "0", Tuple.Create(1, 0x92Eu) }, { "STAR", Tuple.Create(1, 0xB37u) },
            { "EXIT", Tuple.Create(2, 0x03Eu) }, { "UP", Tuple.Create(2, 0x400u) },
            { "DOWN", Tuple.Create(2, 0x92Eu) }, { "MENU", Tuple.Create(2, 0xB37u) },
            { "3", Tuple.Create(3, 0x03Eu) }, { "2", Tuple.Create(3, 0x400u) },
            { "1", Tuple.Create(3, 0x92Eu) }, { "4", Tuple.Create(3, 0xB37u) },
            { "6", Tuple.Create(4, 0x03Eu) }, { "5", Tuple.Create(4, 0x400u) },
            { "8", Tuple.Create(4, 0x92Eu) }, { "7", Tuple.Create(4, 0xB37u) },
        };

        private readonly PY32_DMA dma;
        private readonly LimitTimer timer;
        private readonly Queue<Tuple<bool, string>> pending = new Queue<Tuple<bool, string>>();
        private readonly byte[,] ram = new byte[8, 132];
        private string keys;
        private string frame;
        private long consumed;
        private int wait;
        private bool cs = true, sck, dc, sda, red, green, on, inverse, dirty;
        private byte shift;
        private int bits, page, column, argument;
    }

    // SPI1, polled: a byte written to DR is exchanged with the flash at once.
    [AllowedTranslations(AllowedTranslation.ByteToDoubleWord | AllowedTranslation.WordToDoubleWord)]
    public class PY32_SPI : PY32_Registers
    {
        public PY32_SPI(PY32_SPIFlash flash) { this.flash = flash; }

        public override void Reset()
        {
            base.Reset();
            pending = false;
        }

        public override uint ReadDoubleWord(long offset)
        {
            if(offset == 0x08)               // SR: TXE always, RXNE after a byte
            {
                return pending ? 3u : 2u;
            }
            if(offset == 0x0C)
            {
                pending = false;
            }
            return regs[offset / 4];
        }

        public override void WriteDoubleWord(long offset, uint value)
        {
            if(offset == 0x0C)
            {
                regs[offset / 4] = flash.Transfer((byte)value);
                pending = true;
                return;
            }
            base.WriteDoubleWord(offset, value);
        }

        private bool pending;
        private readonly PY32_SPIFlash flash;
    }
}
