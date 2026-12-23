// The front of the radio on a canvas: tools/emulator/face.py, in the same
// "face units" (710 x 1545).
const SCREEN = [167, 735, 400, 200];
const BLUE = [28, 38, 92], PIXEL = [168, 217, 255];
const rgb = (r, g, b) => `rgb(${r * 255},${g * 255},${b * 255})`;
const ORANGE = rgb(0.95, 0.60, 0.10), WHITE = rgb(0.93, 0.93, 0.93);
const DARK = rgb(0.02, 0.02, 0.02);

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

function box(cr, x, y, w, h, r, fill, edge, line = 4) {
    cr.beginPath();
    cr.roundRect(x, y, w, h, r);
    cr.fillStyle = fill;
    cr.fill();
    if (edge) {
        cr.strokeStyle = edge;
        cr.lineWidth = line;
        cr.stroke();
    }
}

function circle(cr, x, y, r, fill) {
    cr.beginPath();
    cr.arc(x, y, r, 0, 2 * Math.PI);
    cr.fillStyle = fill;
    cr.fill();
}

// returns where the text ends
function text(cr, x, y, string, size, colour = WHITE, centre = false) {
    cr.font = `bold ${size}px sans-serif`;
    const width = cr.measureText(string).width;
    if (centre) x -= width / 2;
    cr.fillStyle = colour;
    cr.fillText(string, x, y);
    return x + width;
}

function body(cr) {
    box(cr, 120, -20, 110, 240, 14, rgb(0.13, 0.13, 0.14), rgb(0.04, 0.04, 0.04));
    box(cr, 112, 40, 126, 30, 6, rgb(0.18, 0.18, 0.19));
    box(cr, 102, 180, 144, 40, 8, rgb(0.10, 0.10, 0.11));
    box(cr, 462, 82, 156, 112, 16, rgb(0.12, 0.12, 0.13), rgb(0.03, 0.03, 0.03));
    for (let i = 0; i < 8; i++) box(cr, 472 + 18 * i, 92, 8, 90, 3, rgb(0.20, 0.20, 0.21));
    box(cr, 455, 188, 170, 30, 8, rgb(0.08, 0.08, 0.09));
    box(cr, 275, 168, 170, 44, 12, rgb(0.10, 0.10, 0.11), rgb(0.22, 0.22, 0.23));
    box(cr, 52, 205, 620, 1325, 46, rgb(0.135, 0.14, 0.15), rgb(0.04, 0.04, 0.045), 6);
    box(cr, 98, 215, 528, 1300, 36, rgb(0.155, 0.16, 0.17));
    box(cr, 662, 430, 30, 330, 10, rgb(0.09, 0.09, 0.10)); // not wired
}

function badge(cr) {
    box(cr, 155, 238, 422, 66, 22, rgb(0.11, 0.11, 0.12), rgb(0.26, 0.26, 0.27), 3);
    const x = text(cr, 216, 290, 'RETE', 56);
    cr.beginPath(); // the tick that is the V
    cr.moveTo(x + 2, 262);
    cr.lineTo(x + 18, 286);
    cr.lineTo(x + 52, 250);
    cr.strokeStyle = rgb(0.93, 0.80, 0.20);
    cr.lineWidth = 11;
    cr.stroke();
    text(cr, x + 42, 290, 'IS', 56);
}

function speaker(cr) {
    box(cr, 128, 325, 470, 340, 24, rgb(0.125, 0.13, 0.14));
    for (const y of [362, 456, 552]) {
        cr.beginPath();
        cr.moveTo(152, y);
        cr.lineTo(572, y);
        cr.lineTo(572, y + 36);
        cr.lineTo(542, y + 70);
        cr.lineTo(182, y + 70);
        cr.lineTo(152, y + 40);
        cr.closePath();
        cr.fillStyle = rgb(0.08, 0.08, 0.09);
        cr.fill();
        cr.strokeStyle = rgb(0.03, 0.03, 0.03);
        cr.lineWidth = 12;
        cr.stroke();
    }
    circle(cr, 186, 588, 7, rgb(0.45, 0.45, 0.46));
    text(cr, 201, 598, 'MIC', 27, rgb(0.45, 0.45, 0.46));
}

let pixels; // the lit area, 128 x 64 drawn at 4x
function screen(cr, frame) {
    const [x, y, w, h] = SCREEN;
    box(cr, x - 30, y - 45, w + 60, h + 90, 28, rgb(0.07, 0.07, 0.08), rgb(0.22, 0.22, 0.23));
    box(cr, x - 8, y - 20, w + 16, h + 40, 6, `rgb(${BLUE})`);
    if (!frame) return;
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

// the LED on top: red for transmit, green for receive
function indicator(cr, leds) {
    const colour = leds & 1 ? [1.0, 0.16, 0.12] : leds & 2 ? [0.15, 0.95, 0.30] : null;
    if (colour) {
        const [r, g, b] = colour.map((c) => c * 255);
        const glow = cr.createRadialGradient(360, 188, 4, 360, 188, 90);
        glow.addColorStop(0, `rgba(${r},${g},${b},0.9)`);
        glow.addColorStop(1, `rgba(${r},${g},${b},0)`);
        circle(cr, 360, 188, 90, glow);
    }
    box(cr, 330, 178, 60, 20, 10, colour ? rgb(...colour) : rgb(0.20, 0.07, 0.07), DARK, 3);
}

function keys(cr, held) {
    const face = rgb(0.115, 0.12, 0.13), pressed = rgb(0.30, 0.31, 0.34);
    const cap = (name, radius, fill, downFill, edge = DARK) => {
        const [x, y, w, h] = KEYS[name];
        const down = held.has(name);
        box(cr, x, y, w, h, radius, down ? downFill : fill, edge, 6);
        return [x, y + (down ? 3 : 0), w, h];
    };
    for (const name of ['PTT', 'PTT2']) {
        const [x, y, w, h] = cap(name, 24, ORANGE, rgb(1.0, 0.80, 0.40));
        cr.save();
        cr.translate(x + w / 2 + 11, y + h / 2);
        cr.rotate(-Math.PI / 2);
        text(cr, 0, 0, name, 30, rgb(0.55, 0.33, 0.02), true);
        cr.restore();
    }
    for (const name of ['SIDE1', 'SIDE2']) { // round, the upper with a pip
        const [x, y, w, h] = cap(name, 26, face, pressed, rgb(0.01, 0.01, 0.01));
        circle(cr, x + w / 2, y + h / 2, 17, held.has(name) ? pressed : rgb(0.07, 0.07, 0.08));
        if (name === 'SIDE1') circle(cr, x + w / 2, y + h / 2, 4, rgb(0.4, 0.4, 0.42));
    }
    cr.beginPath(); // the groove that runs from F through the rocker to A/B
    cr.moveTo(240, 1097);
    cr.lineTo(495, 1097);
    cr.strokeStyle = DARK;
    cr.lineWidth = 5;
    cr.stroke();
    let [x, y, w] = cap('MENU', 24, face, pressed);
    text(cr, x + 48, y + 87, 'F', 52, rgb(0.62, 0.90, 0.40), true);
    [x, y, w] = cap('EXIT', 24, face, pressed);
    text(cr, x + w / 2 + 4, y + 87, 'A/B', 45, rgb(0.95, 0.35, 0.28), true);
    for (const [name, offset] of [['UP', 22], ['DOWN', 38]]) {
        [x, y, w] = cap(name, 18, face, pressed);
        box(cr, x + w / 2 - 33, y + offset, 66, 10, 4, WHITE);
    }
    for (const [name, [large, small]] of Object.entries(PRINT)) {
        [x, y] = cap(name, 24, face, pressed);
        const end = text(cr, x + 16, y + (large === '*' ? 56 : 47), large, 46);
        text(cr, end + 8, y + 42, small, small.length > 4 ? 20 : 23);
    }
}

export function draw(cr, frame, held) {
    cr.clearRect(0, 0, 710, 1545);
    body(cr);
    badge(cr);
    speaker(cr);
    screen(cr, frame);
    indicator(cr, frame ? frame[1024] : 0);
    keys(cr, held);
}
