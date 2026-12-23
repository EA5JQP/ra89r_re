// node bench-node.mjs APP.bin
import { readFileSync } from 'node:fs';
import { bench } from './bench.js';
const wasm = readFileSync(new URL('target/wasm32-unknown-unknown/release/proto.wasm', import.meta.url));
for (let i = 0; i < 3; i++) console.log(await bench(wasm, readFileSync(process.argv[2])));
