// The two transceivers, and one simulated signal for them to hear.
// See docs/ra89r_emulator.md, "The signal model".
using System;
using System.Globalization;
using System.IO;
using Antmicro.Renode.Core;
using Antmicro.Renode.Logging;
using Antmicro.Renode.Peripherals.Bus;

namespace Antmicro.Renode.Peripherals.Miscellaneous
{
    // BK4829 + BK4815 on their shared 3-wire bus.  A register reads back what
    // was last written (0 until then), except the id, what was set from the
    // monitor with SetRegister, and the status registers, which report the
    // signal to a chip that is tuned to it.  Nothing here is RF: the levels
    // are straight lines fitted to the few figures in docs/.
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
            selected = -1;
            clock = false;
            Array.Clear(registers, 0, registers.Length);
            squelchOpen = false;
            pending = latched = flags15 = 0;
            Forget();
            dcsLow = dcsHigh = 0;
            ctcssWord = 0;
        }

        // ---- monitor commands; chip is 4829 or 4815 ----

        public void SetRegister(int chip, int register, int value)
        {
            registers[chip == 4815 ? 1 : 0, register & 0x7F] = (ushort)value;
        }

        public ushort GetRegister(int chip, int register)
        {
            return Read(chip == 4815 ? 1 : 0, register & 0x7F);
        }

        public void TraceTo(string path)
        {
            trace = new StreamWriter(path) { AutoFlush = true };
        }

        // tone: "none", "ctcss:88.5", "dcs:023N" or "dcs:023I" (inverted)
        public void Signal(string mhz, int dbm, string tone)
        {
            double value;
            if(!double.TryParse(mhz, NumberStyles.Float, CultureInfo.InvariantCulture, out value))
            {
                this.Log(LogLevel.Warning, "bad frequency {0}", mhz);
                return;
            }
            frequency = (long)Math.Round(value * 100000);    // 10 Hz units
            level = dbm;
            ctcss = 0;
            dcs = 0;
            try
            {
                if(tone.StartsWith("ctcss:"))
                {
                    ctcss = double.Parse(tone.Substring(6), CultureInfo.InvariantCulture);
                }
                else if(tone.StartsWith("dcs:"))
                {
                    var word = Golay(Convert.ToUInt32(tone.Substring(4, 3), 8) + 0x800);
                    dcs = tone.EndsWith("I") ? word ^ 0x7FFFFF : word;
                }
            }
            catch(Exception)
            {
                this.Log(LogLevel.Warning, "bad tone {0}", tone);
            }
            present = true;
        }

        public void NoSignal()
        {
            present = false;
        }

        // ---- the bus ----

        public void OnGPIO(int number, bool value)
        {
            if(number <= 1)
            {
                if(!value)
                {
                    selected = number;
                    bits = 0;
                    shift = 0;
                    reading = false;
                    addressed = false;
                }
                else if(selected == number)
                {
                    selected = -1;
                }
            }
            else if(number == 2)
            {
                if(value && !clock && selected >= 0)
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
                var read = selected == 0 ? (shift & 0x80) != 0 : (shift & 1) != 0;
                address = (int)(selected == 0 ? shift & 0x7F : (shift >> 1) & 0x7F);
                addressed = true;
                bits = 0;
                shift = 0;
                if(read)
                {
                    reading = true;
                    output = Read(selected, address);
                    Shift();
                }
            }
            else if(addressed && bits == 16)
            {
                if(trace != null)
                {
                    trace.WriteLine("{0} {1:X2} {2:X4}", selected == 0 ? "BK4829" : "BK4815",
                                    address, shift);
                }
                Write(selected, address, (ushort)shift);
                address = (address + 1) & 0x7F;       // burst write
                bits = 0;
                shift = 0;
            }
        }

        private void Shift()
        {
            SDA.Set((output & 0x8000) != 0);
            output = (ushort)(output << 1);
        }

        // ---- the registers ----

        private void Write(int chip, int register, ushort value)
        {
            if(chip == 0)
            {
                if(register == 0x02)                  // writing clears the request
                {
                    latched = pending;
                    pending = 0;
                }
                if(register == 0x07 && (value >> 13) == 0) { ctcssWord = value & 0x1FFF; }
                if(register == 0x08)
                {
                    if((value & 0x8000) != 0) { dcsHigh = value & 0xFFF; }
                    else { dcsLow = value & 0xFFF; }
                }
                if(register == 0x07 || register == 0x08 || register == 0x51 || register == 0x3F)
                {
                    heard4829 = 0;
                }
            }
            else
            {
                if(register == 0x74)                  // write 1 to clear
                {
                    flags15 &= ~value;
                    return;
                }
                if(register == 0x42 || register == 0x5B || register == 0x5C || register == 0x5F)
                {
                    heard4815 = false;
                }
            }
            registers[chip, register] = value;
        }

        private ushort Read(int chip, int register)
        {
            if(register == 0)                         // device id
            {
                return chip == 0 ? (ushort)0x4829 : (ushort)0x4816;
            }
            return chip == 0 ? Read4829(register) : Read4815(register);
        }

        // ---- BK4829 ----

        private bool Tuned(long tuned)
        {
            return present && Math.Abs(tuned - frequency) <= 750;    // +-7.5 kHz
        }

        private long Tuned4829()
        {
            return ((long)registers[0, 0x39] << 16) | registers[0, 0x38];
        }

        // 0x67 is (dBm + 160) * 2; the floors are the ones measured on the radio
        private int Rssi4829()
        {
            var floor = Tuned4829() >= 28000000 ? 58 : 100;
            return Tuned(Tuned4829()) ? Clamp((level + 160) * 2, floor, 511) : floor;
        }

        private ushort Read4829(int register)
        {
            var heard = Tuned(Tuned4829());
            switch(register)
            {
            case 0x67: return (ushort)Rssi4829();
            case 0x65: return (ushort)(heard ? Clamp((-90 - level) * 2, 5, 70) : 70);
            case 0x63: return (ushort)(heard ? Clamp((-90 - level) * 4, 2, 120) : 120);
            case 0x0C:
            {
                Update4829();
                var value = registers[0, 0x0C] & 0x3FFC;
                value |= pending != 0 ? 1 : 0;
                value |= squelchOpen ? 2 : 0;
                value |= codeType << 14;
                return (ushort)value;
            }
            case 0x02: return (ushort)latched;
            case 0x68:                                // measured CTCSS; bit 15: none
                return heard && ctcss > 0 ? (ushort)((int)Math.Round(ctcss * 10) * 10000 / 4843)
                                          : (ushort)0x8000;
            case 0x69: return heard && dcs != 0 ? (ushort)(dcs >> 12) : (ushort)0x8000;
            case 0x6A: return (ushort)(dcs & 0xFFF);
            default: return registers[0, register];
            }
        }

        // Squelch from the chip's RSSI marks (0x78), tones from what was
        // programmed; every change raises its interrupt bit if 0x3F allows it.
        private void Update4829()
        {
            var heard = Tuned(Tuned4829());
            var marks = registers[0, 0x78];
            var rssi = Rssi4829();
            var open = heard && rssi >= (squelchOpen ? marks & 0xFF : marks >> 8);
            if(open != squelchOpen)
            {
                squelchOpen = open;
                Raise(open ? 1 << 2 : 1 << 3);
            }

            var sub = registers[0, 0x51];
            var found = 0;                            // 1 CTCSS, 2 DCS, 3 DCS inverted
            if(heard && (sub & 0x8000) != 0)
            {
                if((sub & 0x1000) != 0)
                {
                    // the chip's own match is wide (docs/ra89r_ctcss.md)
                    if(ctcss > 0 && Math.Abs(ctcssWord / 20.64888 - ctcss) < 3) { found = 1; }
                }
                else if(dcs != 0)
                {
                    var programmed = (uint)((dcsHigh << 12) | dcsLow);
                    found = programmed == dcs ? 2 : programmed == (dcs ^ 0x7FFFFF) ? 3 : 0;
                }
            }
            if(found == heard4829)
            {
                return;
            }
            // The K1 names are inverted: "lost" reports a tone that is there.
            if(found == 1) { Raise(1 << 6); }
            else if(found != 0) { codeType = found == 2 ? 1 : 2; Raise(1 << 8); }
            else if(heard4829 == 1) { Raise(1 << 7); }
            else { Raise(1 << 9); }
            heard4829 = found;
        }

        private void Raise(int bit)
        {
            pending |= bit & registers[0, 0x3F];
        }

        // ---- BK4815 ----

        private long Tuned4815()
        {
            var word = ((ulong)registers[1, 0x71] << 16) | registers[1, 0x72];
            var divider = new ulong[] { 8, 16, 12, 24 }[(registers[1, 0x04] >> 7) & 3];
            return (long)((word * 26000000UL / (divider << 24) + 5) / 10);
        }

        private ushort Read4815(int register)
        {
            var heard = Tuned(Tuned4815());
            switch(register)
            {
            case 0x44:                                // SNR 13:8, RSSI 6:0
            {
                var rssi = heard ? Clamp(level + 126, 12, 127) : 12;
                var snr = heard ? Clamp(level + 120, 0, 63) : 0;
                return (ushort)((snr << 8) | rssi);
            }
            case 0x43: return (ushort)(heard ? Clamp((-90 - level) * 20, 40, 1500) : 1500);
            case 0x74: Update4815(); return (ushort)flags15;
            case 0x5E: Update4815(); return (ushort)((registers[1, 0x5E] & 0xFFF9) | (inverse ? 4 : 0));
            case 0x5C: return (ushort)(registers[1, 0x5C] & ~(1 << 13));
            default: return registers[1, register];
            }
        }

        private void Update4815()
        {
            var demodulator = registers[1, 0x42];
            var found = false;
            var digital = demodulator == 0xD083;
            if(Tuned(Tuned4815()))
            {
                if(demodulator == 0xD103 && registers[1, 0x5C] == 0x4001 && ctcss > 0)
                {
                    var programmed = (registers[1, 0x5B] & 0x1FFF) * 18466.0 / (1 << 19);
                    found = Math.Abs(programmed - ctcss) < 1;
                }
                else if(digital && dcs != 0)
                {
                    var programmed = (uint)(((registers[1, 0x5F] & 0x7FF) << 12)
                                            | (registers[1, 0x60] & 0xFFF));
                    // the chip is given the inverted word for a normal code
                    found = programmed == (dcs ^ 0x7FFFFF) || programmed == dcs;
                    inverse = programmed == dcs;
                }
            }
            if(found == heard4815)
            {
                return;
            }
            heard4815 = found;
            var on = digital ? 1 << 5 : 1 << 8;       // found
            var off = digital ? 1 << 4 : 1 << 7;      // lost
            flags15 = (flags15 & ~(on | off)) | (found ? on : off);
        }

        // ---- helpers ----

        private void Forget()
        {
            heard4829 = 0;
            heard4815 = false;
        }

        private static int Clamp(int value, int low, int high)
        {
            return value < low ? low : value > high ? high : value;
        }

        // the 23-bit DCS word, as dcs.c computes it
        private static uint Golay(uint code)
        {
            var word = code;
            for(var i = 0; i < 12; i++)
            {
                word <<= 1;
                if((word & 0x1000) != 0)
                {
                    word ^= 0x08EA;
                }
            }
            return code | ((word & 0x0FFE) << 11);
        }

        private int selected;
        private bool clock, data, reading, addressed;
        private int bits, address;
        private uint shift;
        private ushort output;
        private StreamWriter trace;
        private readonly ushort[,] registers = new ushort[2, 0x80];

        private bool present;
        private long frequency;
        private int level;
        private double ctcss;
        private uint dcs;

        private bool squelchOpen, heard4815, inverse;
        private int pending, latched, flags15, heard4829, codeType, ctcssWord, dcsHigh, dcsLow;
    }
}
