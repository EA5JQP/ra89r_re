//! The SPI NOR flash and the front panel; ports of PY32_SPIFlash and
//! PY32_FrontPanel in tools/emulator/ra89r_peripherals.cs.
use std::collections::VecDeque;

pub const EEPROM_LEN: usize = 0x20_0000;

/// PY25Q16: 2 MB SPI NOR, mode 0.  Erase and program are instantaneous.
pub struct SpiFlash {
    pub memory: Vec<u8>,
    selected: bool,
    clock: bool,
    mosi: bool,
    write_enabled: bool,
    bits: u32,
    received: u32,
    input: u8,
    output: u8,
    command: u8,
    address: usize,
}

impl SpiFlash {
    pub fn new() -> Self {
        SpiFlash {
            memory: vec![0xFF; EEPROM_LEN], selected: false, clock: false, mosi: false, write_enabled: false,
            bits: 0, received: 0, input: 0, output: 0, command: 0, address: 0,
        }
    }

    pub fn set_mosi(&mut self, value: bool) {
        self.mosi = value;
    }

    /// SCK changed; returns a new level for MISO.
    pub fn set_clock(&mut self, value: bool) -> Option<bool> {
        let rising = value && !self.clock;
        self.clock = value;
        if !rising || !self.selected {
            return None;
        }
        let miso = self.output & 0x80 != 0;
        self.output <<= 1;
        self.input = (self.input << 1) | self.mosi as u8;
        self.bits += 1;
        if self.bits == 8 {
            self.bits = 0;
            self.output = self.byte(self.input);
        }
        Some(miso)
    }

    /// One whole byte from the hardware SPI: what the chip shifts out during it.
    pub fn transfer(&mut self, value: u8) -> u8 {
        if !self.selected {
            return 0xFF;
        }
        let reply = self.output;
        self.output = self.byte(value);
        reply
    }

    /// CS changed (active low).
    pub fn set_cs(&mut self, level: bool) {
        let selected = !level;
        if selected == self.selected {
            return;
        }
        self.selected = selected;
        if selected {
            self.received = 0;
            self.bits = 0;
            self.input = 0;
            self.output = 0xFF;
        } else if self.received > 0 && (self.command == 0x02 || self.command == 0x20) {
            self.write_enabled = false;
        }
    }

    // Takes byte number "received" of this transaction, returns the next reply.
    fn byte(&mut self, value: u8) -> u8 {
        let index = self.received;
        self.received += 1;
        if index == 0 {
            self.command = value;
            self.address = 0;
            match value {
                0x06 => self.write_enabled = true,
                0x04 => self.write_enabled = false,
                0x05 => return if self.write_enabled { 2 } else { 0 },
                0x9F => return 0x85,
                _ => {}
            }
            return 0xFF;
        }
        if self.command == 0x9F {
            return match index { 1 => 0x20, 2 => 0x15, _ => 0xFF };
        }
        if self.command == 0x05 {
            return if self.write_enabled { 2 } else { 0 };
        }
        if index <= 3 {
            self.address = (self.address << 8) | value as usize;
            if index < 3 {
                return 0xFF;
            }
            self.address &= EEPROM_LEN - 1;
            if self.command == 0x20 && self.write_enabled {
                let sector = self.address & !0xFFF;
                self.memory[sector..sector + 0x1000].fill(0xFF);
            }
            return match self.command { 0x03 => self.memory[self.address], 0x90 => 0x85, _ => 0xFF };
        }
        if self.command == 0x0B && index == 4 {
            return self.memory[self.address]; // fast read: one dummy byte first
        }
        if self.command == 0x03 || self.command == 0x0B {
            self.address = (self.address + 1) & (EEPROM_LEN - 1);
            return self.memory[self.address];
        }
        if self.command == 0x02 && self.write_enabled {
            self.memory[self.address] &= value; // programming only clears bits
            self.address = (self.address & !0xFF) | ((self.address + 1) & 0xFF);
        }
        if self.command == 0x90 { 0x14 } else { 0xFF }
    }
}

pub const FRAME_LEN: usize = 8 * 128 + 1;

/// name -> (scan rank, level in the middle of the key's ADC window); the
/// windows are driver/keypad.c's.  PTT2 is not on the ADC ladder.
pub const KEYS: [(&str, usize, u32); 19] = [
    ("PTT", 0, 0x03E), ("SIDE1", 0, 0x526), ("SIDE2", 0, 0x7CA),
    ("9", 1, 0x03E), ("F", 1, 0x400), ("0", 1, 0x92E), ("STAR", 1, 0xB37),
    ("EXIT", 2, 0x03E), ("UP", 2, 0x400), ("DOWN", 2, 0x92E), ("MENU", 2, 0xB37),
    ("3", 3, 0x03E), ("2", 3, 0x400), ("1", 3, 0x92E), ("4", 3, 0xB37),
    ("6", 4, 0x03E), ("5", 4, 0x400), ("8", 4, 0x92E), ("7", 4, 0xB37),
];

pub fn is_key(name: &str) -> bool {
    name == "PTT2" || KEYS.iter().any(|k| k.0 == name)
}

/// The ST7565 panel, the LEDs and the queue of key changes.
pub struct Panel {
    ram: [[u8; 132]; 8],
    cs: bool,
    sck: bool,
    dc: bool,
    sda: bool,
    pub red: bool,
    pub green: bool,
    on: bool,
    inverse: bool,
    shift: u8,
    bits: u32,
    page: usize,
    column: usize,
    argument: u8,
    pending: VecDeque<(bool, String)>,
    wait: u32,
}

impl Panel {
    pub fn new() -> Self {
        Panel {
            ram: [[0; 132]; 8], cs: true, sck: false, dc: false, sda: false, red: false, green: false,
            on: false, inverse: false, shift: 0, bits: 0, page: 0, column: 0, argument: 0,
            pending: VecDeque::new(), wait: 0,
        }
    }

    pub fn set_cs(&mut self, value: bool) {
        if value != self.cs {
            self.bits = 0;
        }
        self.cs = value;
    }
    pub fn set_sck(&mut self, value: bool) {
        if value && !self.sck && !self.cs {
            self.shift = (self.shift << 1) | self.sda as u8;
            self.bits += 1;
            if self.bits == 8 {
                self.bits = 0;
                if self.dc { self.data(self.shift) } else { self.command(self.shift) }
            }
        }
        self.sck = value;
    }
    pub fn set_dc(&mut self, value: bool) {
        self.dc = value;
    }
    pub fn set_sda(&mut self, value: bool) {
        self.sda = value;
    }
    pub fn set_rst(&mut self, value: bool) {
        if !value {
            self.ram = [[0; 132]; 8];
            self.page = 0;
            self.column = 0;
            self.argument = 0;
            self.on = false;
            self.inverse = false;
        }
    }

    fn command(&mut self, c: u8) {
        if self.argument != 0 {
            self.argument = 0; // second byte of 0x81 / 0xF8
            return;
        }
        match c {
            0xB0..=0xBF => self.page = (c & 0x0F) as usize,
            0x10..=0x1F => self.column = (self.column & 0x0F) | (((c & 0x0F) as usize) << 4),
            0x00..=0x0F => self.column = (self.column & 0xF0) | c as usize,
            0x81 | 0xF8 => self.argument = c,
            0xA6 | 0xA7 => self.inverse = c == 0xA7,
            0xAE | 0xAF => self.on = c == 0xAF,
            _ => {}
        }
    }

    fn data(&mut self, d: u8) {
        if self.page < 8 && self.column < 132 {
            self.ram[self.page][self.column] = d;
            self.column += 1;
        }
    }

    pub fn queue(&mut self, down: bool, name: &str) {
        self.pending.push_back((down, name.to_string()));
    }

    pub fn keys_pending(&self) -> bool {
        !self.pending.is_empty() || self.wait > 0
    }

    /// Every 20 ms of radio time.  At most one change per 200 ms, so a quick
    /// press still gets past the debounce and the key beep.
    pub fn tick(&mut self) -> Option<(bool, String)> {
        if self.wait > 0 {
            self.wait -= 1;
            return None;
        }
        let change = self.pending.pop_front();
        if change.is_some() {
            self.wait = 9;
        }
        change
    }

    /// 8 pages of 128 bytes (bit 0 on top), then the LEDs (1 red, 2 green).
    pub fn frame(&self) -> [u8; FRAME_LEN] {
        let mut out = [0; FRAME_LEN];
        for p in 0..8 {
            for x in 0..128 {
                // the glass starts at controller column 4
                let v = self.ram[p][x + 4];
                out[p * 128 + x] = if !self.on { 0 } else if self.inverse { !v } else { v };
            }
        }
        out[8 * 128] = self.red as u8 | ((self.green as u8) << 1);
        out
    }
}
