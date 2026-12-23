// node bench.mjs APP.bin EEPROM.bin
import { readFileSync } from 'node:fs';
import { bench } from './bench.js';
const [app, eeprom] = process.argv.slice(2).map((p) => readFileSync(p));
const wasm = readFileSync(new URL('target/wasm32-unknown-unknown/release/ra89remu.wasm', import.meta.url));
for (let i = 0; i < 3; i++) console.log(await bench(wasm, app, eeprom));
