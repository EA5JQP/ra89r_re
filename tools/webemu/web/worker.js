// The radio, on its own thread: runs the WebAssembly in step with the clock.
// The order of devices::KEYS; PTT2 is the one after them.
const KEYS = ['PTT', 'SIDE1', 'SIDE2', '9', 'F', '0', 'STAR', 'EXIT', 'UP', 'DOWN', 'MENU',
    '3', '2', '1', '4', '6', '5', '8', '7', 'PTT2'];
const SLICE = 10000; // microseconds of radio time
let x, running = false, typed = [];
let due = 0, shown = 0, meter = { wall: 0, radio: 0 };

const bytes = (ptr, length) => new Uint8Array(x.memory.buffer, ptr, length);
const output = () => new TextDecoder().decode(bytes(x.output_ptr(), x.output_len()).slice());

async function load({ app, eeprom, bootloader }) {
    running = false;
    const wasm = await (await fetch('ra89remu.wasm')).arrayBuffer();
    x = (await WebAssembly.instantiate(wasm, {})).instance.exports;
    bytes(x.app_ptr(), app.length).set(app);
    if (bootloader) bytes(x.bootloader_ptr(), bootloader.length).set(bootloader);
    if (eeprom) bytes(x.eeprom_ptr(), eeprom.length).set(eeprom.subarray(0, 0x200000));
    if (x.load(app.length, bootloader?.length ?? 0, Math.min(eeprom?.length ?? 0, 0x200000))) throw new Error('the firmware image does not fit');
    due = performance.now();
    meter = { wall: due, radio: 0 };
    running = true;
    step();
}

// show the frame, the console and the speed
function report(now) {
    const frame = bytes(x.frame(), 1025).slice();
    x.console();
    const message = { type: 'state', frame, console: output() };
    if (now - meter.wall >= 1000) {
        message.speed = meter.radio / (now - meter.wall);
        meter = { wall: now, radio: 0 };
    }
    postMessage(message);
    shown = now;
}

// setTimeout is held to 4 ms when nested, too long to wait when behind
const channel = new MessageChannel();
channel.port1.onmessage = () => step();

function step() {
    if (!running) return;
    let now = performance.now();
    if (now - due > 250) due = now - 250; // too far behind to catch up
    const until = now + 30;                // let messages in
    while (due <= now && now < until) {
        if (typed.length) x.receive(typed.shift());
        if (x.run(SLICE) < 0) {
            running = false;
            x.fault();
            postMessage({ type: 'error', text: 'the CPU stopped: ' + output() });
            report(now);
            return;
        }
        due += SLICE / 1000;
        meter.radio += SLICE / 1000;
        now = performance.now();
    }
    if (now - shown >= 30) report(now);
    if (due <= now) channel.port2.postMessage(0);
    else setTimeout(step, due - now);
}

function command(line) {
    const input = new TextEncoder().encode(line).subarray(0, 256);
    bytes(x.input_ptr(), input.length).set(input);
    const failed = x.command(input.length) !== 0;
    const text = output();
    report(performance.now());
    return { failed, text };
}

// one message at a time: a command must not overtake the load before it
let turn = Promise.resolve();
onmessage = ({ data }) => { turn = turn.then(() => handle(data)); };

async function handle(data) {
    try {
        if (data.type === 'load') await load(data);
        else if (!x) { if (data.type === 'command') postMessage({ type: 'reply', id: data.id, failed: true, text: 'no firmware loaded' }); }
        else if (data.type === 'key') x.key(KEYS.indexOf(data.name), data.down);
        else if (data.type === 'type') typed.push(...new TextEncoder().encode(data.text));
        else if (data.type === 'command') postMessage({ type: 'reply', id: data.id, ...command(data.line) });
    } catch (e) {
        running = false;
        postMessage({ type: 'error', text: String(e.message ?? e) });
    }
}
