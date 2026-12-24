import { draw, keyAt, WIDTH, HEIGHT } from './face.js';

const $ = (id) => document.getElementById(id);
const canvas = $('radio'), cr = canvas.getContext('2d');
const worker = new Worker('worker.js');
const held = new Set();
const waiting = new Map(); // command id -> resolve
let frame = null;
let speed = null; // radio seconds per second, over the last one

const PC_KEYS = {
    ArrowUp: 'UP', ArrowDown: 'DOWN', Enter: 'MENU', Escape: 'EXIT', '#': 'F', '*': 'STAR', ' ': 'PTT', F1: 'SIDE1', F2: 'SIDE2',
};
for (let d = 0; d < 10; d++) PC_KEYS[d] = String(d);

// The canvas has as many pixels as it covers on the display, so it stays sharp.
function redraw() {
    cr.setTransform(canvas.width / WIDTH, 0, 0, canvas.height / HEIGHT, 0, 0);
    draw(cr, frame, held);
}
new ResizeObserver(() => {
    const [fit] = fitted();
    canvas.width = Math.round(WIDTH * fit * devicePixelRatio);
    canvas.height = Math.round(HEIGHT * fit * devicePixelRatio);
    redraw();
}).observe(canvas);

// how the radio sits in the canvas element: scale and top left, in page pixels
function fitted() {
    const r = canvas.getBoundingClientRect();
    const scale = Math.min(r.width / WIDTH, r.height / HEIGHT) || 1;
    return [scale, r.left + (r.width - WIDTH * scale) / 2, r.top + (r.height - HEIGHT * scale) / 2];
}

function status(kind, label) {
    $('state').className = `pill ${kind}`;
    $('state').lastElementChild.textContent = label;
}

function key(name, down) {
    if (down === held.has(name)) return; // keyboard auto-repeat
    down ? held.add(name) : held.delete(name);
    worker.postMessage({ type: 'key', name, down });
    redraw();
}
const releaseAll = () => [...held].forEach((name) => key(name, false));

// the key under the pointer
function under(event) {
    const [scale, left, top] = fitted();
    return keyAt((event.clientX - left) / scale, (event.clientY - top) / scale);
}
let pointed = null;
canvas.addEventListener('pointerdown', (e) => {
    document.activeElement?.blur();
    pointed = under(e);
    if (pointed) {
        e.preventDefault();
        try { canvas.setPointerCapture(e.pointerId); } catch { /* a synthetic event */ }
        key(pointed, true);
    }
});
for (const type of ['pointerup', 'pointercancel']) {
    canvas.addEventListener(type, () => { if (pointed) key(pointed, false); pointed = null; });
}
canvas.addEventListener('pointermove', (e) => {
    const name = under(e);
    canvas.style.cursor = name ? 'pointer' : '';
    canvas.title = name ?? '';
});
addEventListener('contextmenu', (e) => { if (e.target === canvas) e.preventDefault(); });
addEventListener('blur', releaseAll); // a release out of the window is never seen
for (const [type, down] of [['keydown', true], ['keyup', false]]) {
    addEventListener(type, (e) => {
        if (e.target instanceof HTMLInputElement || e.ctrlKey || e.altKey || e.metaKey) return;
        const name = PC_KEYS[e.key];
        if (name) { e.preventDefault(); key(name, down); }
    });
}

let nextId = 0;
function command(line) {
    return new Promise((resolve) => {
        waiting.set(++nextId, resolve);
        worker.postMessage({ type: 'command', line, id: nextId });
    });
}

worker.onmessage = ({ data }) => {
    if (data.type === 'state') {
        frame = data.frame;
        redraw();
        if (data.console) {
            const log = $('console');
            const bottom = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
            log.textContent = (log.textContent + data.console.replace(/\r/g, '')).slice(-200000);
            if (bottom) log.scrollTop = log.scrollHeight;
        }
        if (data.speed !== undefined) {
            speed = data.speed;
            status(speed > 0.95 ? 'ok' : 'slow', speed > 0.95 ? 'Running in real time' : `Running at ${speed.toFixed(2)}× real time`);
        }
    } else if (data.type === 'reply') {
        waiting.get(data.id)?.(data);
        waiting.delete(data.id);
    } else {
        status('bad', data.text);
    }
};

async function signal() {
    const kind = $('tone-kind').value;
    $('tone-label').hidden = kind === 'none';
    $('dbm-shown').textContent = `${$('dbm').value} dBm`;
    const value = $('tone').value.replace(/\s/g, '');
    const tone = kind === 'none' ? 'none' : kind === 'ctcss' ? `ctcss:${value}` : `dcs:${value.padStart(3, '0')}${kind === 'dcsi' ? 'I' : 'N'}`;
    const on = $('on-air').checked;
    const reply = await command(on ? `signal ${$('mhz').value.trim()} ${$('dbm').value} ${tone}` : 'signal off');
    if (reply.failed) {
        status('bad', reply.text);
        $('on-air').checked = false;
    }
}
for (const id of ['on-air', 'mhz', 'dbm', 'tone']) $(id).addEventListener('change', signal);
$('dbm').addEventListener('input', () => { $('dbm-shown').textContent = `${$('dbm').value} dBm`; });
$('tone-kind').addEventListener('change', () => {
    $('tone').value = $('tone-kind').value === 'ctcss' ? '88.5' : '023';
    signal();
});
$('clear').addEventListener('click', () => { $('console').textContent = ''; });

$('typed').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
        worker.postMessage({ type: 'type', text: $('typed').value });
        $('typed').value = '';
    }
});

function start(images, name) {
    releaseAll();
    $('console').textContent = '';
    $('running-image').textContent = `Running ${name}.`;
    $('on-air').checked = false;
    status('', 'Starting');
    worker.postMessage({ type: 'load', ...images });
}
const chosen = async (id) => {
    const file = $(id).files[0];
    return file ? new Uint8Array(await file.arrayBuffer()) : null;
};
$('start').addEventListener('click', async (e) => {
    e.target.blur();
    const app = await chosen('app');
    if (!app) { status('bad', 'Choose a firmware image first'); return; }
    start({ app, eeprom: await chosen('eeprom'), bootloader: await chosen('bootloader') }, $('app').files[0].name);
});

const get = async (path) => {
    const r = await fetch(path);
    return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
};

// Commands that only make sense with a page; the rest go to the radio.
async function relayed(line) {
    const [word, ...rest] = line.split(/\s+/);
    if (word === 'speed') return { failed: false, text: speed === null ? 'not yet known' : `${speed.toFixed(2)} x real time` };
    if (word === 'face') return { failed: false, text: canvas.toDataURL('image/png') };
    if (word === 'click') { // click X Y [SECONDS], in face units: through the real handlers
        const [fx, fy, seconds = 0.3] = rest.map(Number);
        const [scale, left, top] = fitted();
        const at = {
            pointerId: 1, bubbles: true,
            clientX: left + fx * scale,
            clientY: top + fy * scale,
        };
        canvas.dispatchEvent(new PointerEvent('pointerdown', at));
        await new Promise((done) => setTimeout(done, 1000 * seconds));
        canvas.dispatchEvent(new PointerEvent('pointerup', at));
        return { failed: false, text: '' };
    }
    return command(line);
}

// With `ra89r-emu ... -c "serve PORT"` the page takes its images and commands
// from there.  On any other web server it starts the firmware published beside
// it, demo.bin, if there is one, and takes the user's own files.
async function bridge() {
    if (!(await fetch('bridge')).ok) {
        const demo = await get('demo.bin');
        if (demo) {
            const run = () => {
                start({ app: demo }, 'the open firmware, ra89r_fw, with an empty flash chip');
                // an empty chip has no channels: type a frequency into each VFO
                for (const line of ['run 4', 'key 1 4 5 5 0 0', 'key EXIT 4 3 3 5 0 0', 'key EXIT']) command(line);
                $('mhz').value = '145.500';
            };
            $('demo').hidden = false;
            $('demo').addEventListener('click', (e) => { e.target.blur(); run(); });
            run();
        } else {
            $('own').open = true;
        }
        return;
    }
    const app = await get('app.bin');
    if (app) start({ app, eeprom: await get('eeprom.bin'), bootloader: await get('bootloader.bin') }, 'the images given to ra89r-emu');
    else $('own').open = true;
    for (;;) {
        try {
            const r = await fetch('next');
            if (r.status !== 200) continue;
            const reply = await relayed((await r.text()).trim());
            await fetch('reply', {
                method: 'POST', body: reply.text,
                headers: { 'X-Command': r.headers.get('X-Command'), 'X-Failed': reply.failed ? '1' : '0' },
            });
        } catch {
            status('bad', 'Lost ra89r-emu');
            return;
        }
    }
}
bridge();
