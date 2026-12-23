// The front of the radio on a canvas, in the "face units" (710 x 1545) and with
// the key and screen positions of tools/emulator/face.py.  No maker's badge.
const SCREEN = [167, 735, 400, 200];
const BLUE = [28, 38, 92], PIXEL = [168, 217, 255];
export const WIDTH = 710, HEIGHT = 1545;
const WHITE = '#e9ebef';

// name -> [x, y, w, h].  The names are the model's: the radio's F is MENU,
// A/B is EXIT, # is F.
export const KEYS = {
    PTT: [8, 390, 62, 200], PTT2: [8, 615, 62, 200], SIDE1: [16, 850, 52, 100], SIDE2: [16, 965, 52, 100],
    MENU: [162, 1030, 114, 133], UP: [294, 1030, 144, 65], DOWN: [294, 1098, 144, 65], EXIT: [460, 1030, 112, 133],
};
[['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9'], ['STAR', '0', 'F']].forEach((names, row) =>
    names.forEach((name, column) => { KEYS[name] = [162 + 143 * column, 1175 + 74 * row, 124, 63]; }));

const PRINT = {
    1: ['1', 'SCAN'], 2: ['2', 'STE'], 3: ['3', 'VOX'], 4: ['4', 'PWR'], 5: ['5', 'SQL'], 6: ['6', 'DW'],
    7: ['7', 'LED'], 8: ['8', 'LIGHT'], 9: ['9', 'BEEP'], STAR: ['*', 'LOCK'], 0: ['0', 'CH'], F: ['#', 'RADIO'],
};

export function keyAt(x, y) {
    return Object.keys(KEYS).find((name) => {
        const [left, top, w, h] = KEYS[name];
        return x >= left && x < left + w && y >= top && y < top + h;
    }) ?? null;
}

function path(cr, x, y, w, h, r) {
    cr.beginPath();
    cr.roundRect(x, y, w, h, r);
}

// a top-to-bottom gradient over [y, y + h]
function shade(cr, y, h, ...colours) {
    const g = cr.createLinearGradient(0, y, 0, y + h);
    colours.forEach((c, i) => g.addColorStop(i / (colours.length - 1), c));
    return g;
}

// left to right, for round things seen from the side
function round(cr, x, w, ...colours) {
    const g = cr.createLinearGradient(x, 0, x + w, 0);
    colours.forEach((c, i) => g.addColorStop(i / (colours.length - 1), c));
    return g;
}

function box(cr, x, y, w, h, r, fill, edge, line = 2) {
    path(cr, x, y, w, h, r);
    cr.fillStyle = fill;
    cr.fill();
    if (edge) {
        cr.strokeStyle = edge;
        cr.lineWidth = line;
        cr.stroke();
    }
}

// shadows are in canvas pixels, not face units
function shadowed(cr, blur, drop, draw) {
    const scale = cr.getTransform().a;
    cr.save();
    cr.shadowColor = 'rgba(0,0,0,0.55)';
    cr.shadowBlur = blur * scale;
    cr.shadowOffsetY = drop * scale;
    draw();
    cr.restore();
}

function circle(cr, x, y, r, fill) {
    cr.beginPath();
    cr.arc(x, y, r, 0, 2 * Math.PI);
    cr.fillStyle = fill;
    cr.fill();
}

// returns where the text ends
function text(cr, x, y, string, size, colour = WHITE, centre = false, weight = 600) {
    cr.font = `${weight} ${size}px system-ui, "Segoe UI", Roboto, sans-serif`;
    const width = cr.measureText(string).width;
    if (centre) x -= width / 2;
    cr.fillStyle = colour;
    cr.fillText(string, x, y);
    return x + width;
}

function body(cr) {
    // antenna
    box(cr, 122, -30, 106, 250, 18, round(cr, 122, 106, '#08090a', '#34373d', '#141518', '#050506'));
    box(cr, 112, 40, 126, 30, 8, round(cr, 112, 126, '#101114', '#43474f', '#1b1d21', '#0a0b0c'));
    box(cr, 102, 182, 144, 36, 8, round(cr, 102, 144, '#0b0c0e', '#2f3238', '#0b0c0e'));
    // volume knob, knurled
    box(cr, 462, 82, 156, 116, 18, round(cr, 462, 156, '#0c0d0f', '#3a3e46', '#1a1c20', '#08090a'));
    for (let i = 0; i < 11; i++) {
        box(cr, 473 + 13 * i, 96, 5, 92, 2, 'rgba(0,0,0,0.5)');
        box(cr, 478 + 13 * i, 96, 2, 92, 1, 'rgba(255,255,255,0.07)');
    }
    box(cr, 468, 84, 144, 9, 4, 'rgba(255,255,255,0.10)');
    box(cr, 455, 188, 170, 30, 8, round(cr, 455, 170, '#08090a', '#25272c', '#08090a'));
    box(cr, 275, 168, 170, 44, 12, shade(cr, 168, 44, '#2a2d33', '#121316'));
    // the flush side key (the model has no such key)
    box(cr, 658, 430, 34, 330, 12, round(cr, 658, 34, '#1a1c20', '#2c2f36', '#0c0d0f'));
    // case
    shadowed(cr, 30, 12, () => box(cr, 52, 205, 620, 1325, 52, shade(cr, 205, 1325, '#32363e', '#1d1f24', '#15161a')));
    box(cr, 54, 207, 616, 1321, 50, round(cr, 52, 620, 'rgba(255,255,255,0.10)', 'rgba(255,255,255,0)', 'rgba(255,255,255,0)', 'rgba(0,0,0,0.35)'));
    box(cr, 96, 222, 532, 1290, 40, shade(cr, 222, 1290, '#24272d', '#1a1c21'), 'rgba(0,0,0,0.6)', 3);
    path(cr, 98, 224, 528, 1286, 38);
    cr.strokeStyle = shade(cr, 224, 300, 'rgba(255,255,255,0.12)', 'rgba(255,255,255,0.02)');
    cr.lineWidth = 2;
    cr.stroke();
}

function badge(cr) {
    cr.letterSpacing = '10px';
    text(cr, 368, 282, 'RA89R', 46, '#d7dae0', true, 700);
    cr.letterSpacing = '0px';
    box(cr, 303, 300, 120, 3, 1.5, '#e8a33d');
}

function speaker(cr) {
    box(cr, 128, 325, 470, 340, 28, shade(cr, 325, 340, '#14161a', '#1c1f24'), 'rgba(0,0,0,0.7)', 3);
    for (let i = 0; i < 9; i++) {
        const y = 352 + 31 * i, inset = i === 0 || i === 8 ? 26 : 0;
        box(cr, 154 + inset, y, 418 - 2 * inset, 13, 6.5, '#07080a');
        box(cr, 160 + inset, y + 13, 406 - 2 * inset, 2, 1, 'rgba(255,255,255,0.09)');
    }
    circle(cr, 172, 643, 6, '#050506');
    text(cr, 188, 651, 'MIC', 20, '#5d6470');
}

let pixels; // the lit area, 128 x 64
function screen(cr, frame) {
    const [x, y, w, h] = SCREEN;
    shadowed(cr, 10, 4, () => box(cr, x - 30, y - 45, w + 60, h + 90, 26, '#08090b'));
    box(cr, x - 30, y - 45, w + 60, h + 90, 26, shade(cr, y - 45, h + 90, '#15171b', '#08090b'), 'rgba(255,255,255,0.14)');
    box(cr, x - 9, y - 21, w + 18, h + 42, 8, '#000');
    box(cr, x - 8, y - 20, w + 16, h + 40, 7, `rgb(${BLUE})`);
    if (frame) {
        pixels ??= new OffscreenCanvas(128, 64);
        const small = pixels.getContext('2d');
        const image = small.createImageData(128, 64);
        for (let py = 0; py < 64; py++) {
            for (let px = 0; px < 128; px++) {
                const lit = (frame[(py >> 3) * 128 + px] >> (py & 7)) & 1;
                image.data.set([...(lit ? PIXEL : BLUE), 255], 4 * (128 * py + px));
            }
        }
        small.putImageData(image, 0, 0);
        cr.imageSmoothingEnabled = false;
        cr.drawImage(pixels, x, y, w, h);
    }
    // glass
    const gloss = cr.createLinearGradient(x - 30, y - 45, x + w * 0.7, y + h);
    gloss.addColorStop(0, 'rgba(255,255,255,0.10)');
    gloss.addColorStop(0.45, 'rgba(255,255,255,0.02)');
    gloss.addColorStop(0.46, 'rgba(255,255,255,0)');
    box(cr, x - 30, y - 45, w + 60, h + 90, 26, gloss);
}

// the LED on top: red for transmit, green for receive
function indicator(cr, leds) {
    const colour = leds & 1 ? [255, 60, 50] : leds & 2 ? [40, 240, 110] : null;
    if (colour) {
        const glow = cr.createRadialGradient(360, 188, 4, 360, 188, 90);
        glow.addColorStop(0, `rgba(${colour},0.85)`);
        glow.addColorStop(1, `rgba(${colour},0)`);
        circle(cr, 360, 188, 90, glow);
    }
    box(cr, 330, 178, 60, 20, 10, colour ? `rgb(${colour})` : '#321114', '#050506', 3);
}

// one key cap, raised unless held; returns its (possibly sunk) position
function cap(cr, held, name, r, up, down) {
    const [x, y, w, h] = KEYS[name];
    const sunk = held.has(name), dy = sunk ? 3 : 0;
    box(cr, x - 3, y - 3, w + 6, h + 9, r + 3, 'rgba(0,0,0,0.55)');
    if (!sunk) shadowed(cr, 7, 5, () => box(cr, x, y, w, h, r, '#000'));
    box(cr, x, y + dy, w, h, r, shade(cr, y + dy, h, ...(sunk ? down : up)));
    path(cr, x + 1, y + dy + 1, w - 2, h - 2, r - 1);
    cr.strokeStyle = shade(cr, y + dy, h, 'rgba(255,255,255,0.22)', 'rgba(255,255,255,0.03)');
    cr.lineWidth = 2;
    cr.stroke();
    return [x, y + dy, w, h];
}

function keys(cr, held) {
    const face = ['#3a3e47', '#24272d'], pressed = ['#171a1f', '#3b414d'];
    for (const name of ['PTT', 'PTT2']) {
        const [x, y, w, h] = cap(cr, held, name, 22, ['#f4b04a', '#d98816'], ['#b56d0c', '#ffc868']);
        cr.save();
        cr.translate(x + w / 2 + 10, y + h / 2);
        cr.rotate(-Math.PI / 2);
        cr.letterSpacing = '3px';
        text(cr, 0, 0, name, 27, 'rgba(60,35,0,0.75)', true, 700);
        cr.restore();
    }
    for (const name of ['SIDE1', 'SIDE2']) { // round, the upper with a pip
        const [x, y, w, h] = cap(cr, held, name, 24, face, pressed);
        circle(cr, x + w / 2, y + h / 2, 16, 'rgba(0,0,0,0.35)');
        if (name === 'SIDE1') circle(cr, x + w / 2, y + h / 2, 4, '#8b93a3');
    }
    let [x, y, w] = cap(cr, held, 'MENU', 24, face, pressed);
    text(cr, x + w / 2, y + 84, 'F', 52, '#a5e07a', true, 700);
    [x, y, w] = cap(cr, held, 'EXIT', 24, face, pressed);
    text(cr, x + w / 2, y + 82, 'A/B', 40, '#f4776a', true, 700);
    for (const [name, way] of [['UP', -1], ['DOWN', 1]]) {
        let h;
        [x, y, w, h] = cap(cr, held, name, 18, face, pressed);
        cr.beginPath(); // a chevron
        cr.moveTo(x + w / 2 - 22, y + h / 2 - 8 * way);
        cr.lineTo(x + w / 2, y + h / 2 + 8 * way);
        cr.lineTo(x + w / 2 + 22, y + h / 2 - 8 * way);
        cr.strokeStyle = WHITE;
        cr.lineWidth = 7;
        cr.lineCap = cr.lineJoin = 'round';
        cr.stroke();
    }
    for (const [name, [large, small]] of Object.entries(PRINT)) {
        [x, y] = cap(cr, held, name, 20, face, pressed);
        text(cr, x + 32, y + (large === '*' ? 55 : 45), large, 40, WHITE, true);
        text(cr, x + 57, y + 40, small, small.length > 4 ? 17 : 19, '#9aa2b2');
    }
}

// cr may be scaled; draw() itself works in face units
export function draw(cr, frame, held) {
    cr.clearRect(0, 0, WIDTH, HEIGHT);
    body(cr);
    badge(cr);
    speaker(cr);
    screen(cr, frame);
    indicator(cr, frame ? frame[1024] : 0);
    keys(cr, held);
}
