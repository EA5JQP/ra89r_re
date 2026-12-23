// Shared by Node and the browser: instantiate, then time each workload.
export const NAMES = ['lcd blit', 'bus write', 'bus read', 'draw text', 'draw line', 'sprintf'];
export async function bench(wasm, app, seconds = 1) {
    const { instance } = await WebAssembly.instantiate(wasm, {});
    const x = instance.exports;
    new Uint8Array(x.memory.buffer, x.image_ptr(), app.length).set(app);
    x.load(app.length);
    const out = [];
    for (let k = 0; k < NAMES.length; k++) {
        let total = 0;
        const t0 = performance.now();
        while (performance.now() - t0 < seconds * 1000) {
            const n = x.run(k, 50);
            if (n < 0) throw new Error(NAMES[k] + ' stopped');
            total += n;
        }
        out.push(`${NAMES[k]} ${Math.round(total / (performance.now() - t0) / 1000)}`);
    }
    return out.join(' | ');
}
