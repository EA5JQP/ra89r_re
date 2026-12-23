#!/usr/bin/env python3
"""bench-browser.py APP.bin EEPROM.bin: bench.js in headless Firefox."""
import http.server, os, shutil, subprocess, sys, tempfile, threading

HERE = os.path.dirname(os.path.abspath(__file__))
PAGE = b"""<!doctype html><script type="module">
import { bench } from './bench.js';
const get = async (p) => new Uint8Array(await (await fetch(p)).arrayBuffer());
try {
    const wasm = await get('emu.wasm'), app = await get('app.bin'), eeprom = await get('eeprom.bin');
    for (let i = 0; i < 3; i++) await fetch('result', { method: 'POST', body: await bench(wasm, app, eeprom) });
} catch (e) { await fetch('result', { method: 'POST', body: 'error ' + e }); }
await fetch('done', { method: 'POST' });
</script>"""
FILES = {"/": (None, "text/html"), "/bench.js": (os.path.join(HERE, "bench.js"), "text/javascript"),
         "/emu.wasm": (os.path.join(HERE, "target/wasm32-unknown-unknown/release/ra89remu.wasm"), "application/wasm"),
         "/app.bin": (os.path.abspath(sys.argv[1]), "application/octet-stream"),
         "/eeprom.bin": (os.path.abspath(sys.argv[2]), "application/octet-stream")}
done = threading.Event()


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path not in FILES:
            return self.send_error(404)
        path, kind = FILES[self.path]
        body = PAGE if path is None else open(path, "rb").read()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        if self.path == "/done":
            done.set()
        else:
            print(body, flush=True)
        self.send_response(204)
        self.end_headers()


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
with tempfile.TemporaryDirectory() as profile:
    browser = subprocess.Popen(["firefox", "--headless", "--no-remote", "--profile", profile,
                                "http://127.0.0.1:%d/" % server.server_port],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = done.wait(120)
    browser.terminate()
    browser.wait(20)
server.shutdown()
sys.exit(0 if ok else "browser did not finish")
