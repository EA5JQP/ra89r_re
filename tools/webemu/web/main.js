import { draw, keyAt } from './face.js';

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

const redraw = () => draw(cr, frame, held);
redraw();

function key(name, down) {
    if (down === held.has(name)) return; // keyboard auto-repeat
    down ? held.add(name) : held.delete(name);
    worker.postMessage({ type: 'key', name, down });
    redraw();
}
const releaseAll = () => [...held].forEach((name) => key(name, false));

// the key under the pointer: the canvas is scaled to fit, keeping its shape
function under(event) {
    const r = canvas.getBoundingClientRect();
    const scale = Math.min(r.width / canvas.width, r.height / canvas.height);
    return keyAt((event.clientX - r.left - (r.width - canvas.width * scale) / 2) / scale,
        (event.clientY - r.top - (r.height - canvas.height * scale) / 2) / scale);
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
            log.textContent = (log.textContent + data.console.replace(/\r/g, '')).slice(-20000);
            if (bottom) log.scrollTop = log.scrollHeight;
        }
        if (data.speed !== undefined) {
            speed = data.speed;
            $('status').textContent = data.speed > 0.95 ? '' : `running at ${data.speed.toFixed(2)} x real time`;
        }
    } else if (data.type === 'reply') {
        waiting.get(data.id)?.(data);
        waiting.delete(data.id);
    } else {
        $('status').textContent = data.text;
    }
};

async function signal() {
    const on = $('on-air').checked;
    const tone = $('tone').value.replace(/\s/g, '') || 'none';
    const reply = await command(on ? `signal ${$('mhz').value.trim()} ${Math.round(+$('dbm').value)} ${tone}` : 'signal off');
    if (reply.failed) {
        $('status').textContent = reply.text;
        $('on-air').checked = false;
    }
}
for (const id of ['on-air', 'mhz', 'dbm', 'tone']) $(id).addEventListener('change', signal);

$('typed').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
        worker.postMessage({ type: 'type', text: $('typed').value });
        $('typed').value = '';
    }
});

function start(images) {
    releaseAll();
    $('console').textContent = '';
    $('status').textContent = '';
    $('on-air').checked = false;
    worker.postMessage({ type: 'load', ...images });
}
const chosen = async (id) => {
    const file = $(id).files[0];
    return file ? new Uint8Array(await file.arrayBuffer()) : null;
};
$('start').addEventListener('click', async (e) => {
    e.target.blur();
    const app = await chosen('app');
    if (!app) { $('status').textContent = 'Choose a firmware image first.'; return; }
    start({ app, eeprom: await chosen('eeprom'), bootloader: await chosen('bootloader') });
});

// Commands that only make sense with a page; the rest go to the radio.
async function relayed(line) {
    const [word, ...rest] = line.split(/\s+/);
    if (word === 'speed') return { failed: false, text: speed === null ? 'not yet known' : `${speed.toFixed(2)} x real time` };
    if (word === 'face') return { failed: false, text: canvas.toDataURL('image/png') };
    if (word === 'click') { // click X Y [SECONDS], in face units: through the real handlers
        const [fx, fy, seconds = 0.3] = rest.map(Number);
        const r = canvas.getBoundingClientRect();
        const scale = Math.min(r.width / canvas.width, r.height / canvas.height);
        const at = {
            pointerId: 1, bubbles: true,
            clientX: r.left + (r.width - canvas.width * scale) / 2 + fx * scale,
            clientY: r.top + (r.height - canvas.height * scale) / 2 + fy * scale,
        };
        canvas.dispatchEvent(new PointerEvent('pointerdown', at));
        await new Promise((done) => setTimeout(done, 1000 * seconds));
        canvas.dispatchEvent(new PointerEvent('pointerup', at));
        return { failed: false, text: '' };
    }
    return command(line);
}

// With `ra89r-emu ... -c "serve PORT"` the page takes its images and commands
// from there; on any other web server it waits for the user's files.
async function bridge() {
    const get = async (path) => {
        const r = await fetch(path);
        return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
    };
    if (!(await fetch('bridge')).ok) return;
    const app = await get('app.bin');
    if (app) start({ app, eeprom: await get('eeprom.bin'), bootloader: await get('bootloader.bin') });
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
            $('status').textContent = 'lost ra89r-emu';
            return;
        }
    }
}
bridge();
