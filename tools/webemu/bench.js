// Speed of the WebAssembly build, for Node (bench.mjs) and browsers
// (bench-browser.py).  Three phases of radio time: booting, idling on the main
// screen, and the same with WFI doing nothing, so the CPU never rests.
export async function bench(wasm, app, eeprom) {
    const { instance } = await WebAssembly.instantiate(wasm, {});
    const x = instance.exports;
    new Uint8Array(x.memory.buffer, x.app_ptr(), app.length).set(app);
    new Uint8Array(x.memory.buffer, x.eeprom_ptr(), eeprom.length).set(eeprom);
    if (x.load(app.length, 0, eeprom.length)) throw new Error('load failed');
    const lines = [];
    function measure(name, slices) {
        let instructions = 0;
        const t0 = performance.now();
        for (let i = 0; i < slices; i++) {
            const n = x.run(20000);
            if (n < 0) throw new Error('fault');
            instructions += n;
        }
        const wall = (performance.now() - t0) / 1000, radio = slices * 0.02;
        lines.push(`${name}: ${(radio / wall).toFixed(1)} x real time, ${(instructions / wall / 1e6).toFixed(0)} M instructions/s, ` +
            `${(instructions / radio / 1e6).toFixed(0)} M per radio second`);
    }
    measure('boot', 200);
    measure('main screen', 1500);
    x.spin();
    measure('always busy', 250);
    return lines.join('; ');
}
