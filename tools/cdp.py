"""Drive a headless Chrome over its debugging port, with the standard library only.

Start one with:  docker run -d --rm --init --name cq-chrome --network host \
  --entrypoint /headless-shell/headless-shell chromedp/headless-shell --no-sandbox \
  --remote-debugging-address=127.0.0.1 --remote-debugging-port=9333 \
  --remote-allow-origins='*' --autoplay-policy=no-user-gesture-required
"""
import base64, json, os, socket, struct, time, urllib.request


class Tab:
    def __init__(self, url, width=1440, height=900, port=9333):
        request = urllib.request.Request(f"http://127.0.0.1:{port}/json/new?about:blank", method="PUT")
        path = "/" + json.load(urllib.request.urlopen(request, timeout=10))["webSocketDebuggerUrl"].split("/", 3)[3]
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=25)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(
            f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode()
        )
        self.file = self.sock.makefile("rb")
        while self.file.readline() != b"\r\n":
            pass
        self.next_id, self.errors = 0, []
        self.call("Runtime.enable")
        self.call("Page.enable")
        self.call("Emulation.setDeviceMetricsOverride", width=width, height=height, deviceScaleFactor=1, mobile=False)
        self.call("Page.navigate", url=url)

    def call(self, method, **params):
        self.next_id += 1
        data = json.dumps({"id": self.next_id, "method": method, "params": params}).encode()
        size, mask = len(data), os.urandom(4)
        head = bytes([128 | size]) if size < 126 else bytes([254]) + struct.pack(">H", size) if size < 65536 else bytes([255]) + struct.pack(">Q", size)
        self.sock.sendall(b"\x81" + head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))
        while True:
            _, size = self.file.read(2)
            size &= 127
            if size == 126:
                size = struct.unpack(">H", self.file.read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self.file.read(8))[0]
            reply = json.loads(self.file.read(size))
            if reply.get("method") == "Runtime.exceptionThrown":
                self.errors.append(json.dumps(reply["params"])[:600])
            if reply.get("id") == self.next_id:
                return reply.get("result", reply)

    def js(self, code):
        """Evaluate and return a plain value. Promises are awaited. import('/x.js') finds the module the page itself uses."""
        code = code.replace("import('/", "import(document.querySelector('script[type=module]').src.replace(/main.js$/, '') + '")
        return self.call("Runtime.evaluate", expression=code, returnByValue=True, awaitPromise=True).get("result", {}).get("value")

    def mouse(self, kind, x, y):
        down = kind != "mouseReleased"
        self.call("Input.dispatchMouseEvent", type=kind, x=x, y=y, button="left", buttons=int(down), clickCount=1)

    def click(self, x, y):
        self.mouse("mousePressed", x, y)
        self.mouse("mouseReleased", x, y)

    def drag(self, x, y, to_x, to_y):
        self.mouse("mousePressed", x, y)
        for part in (0.3, 0.7, 1):
            self.mouse("mouseMoved", x + (to_x - x) * part, y + (to_y - y) * part)
        self.mouse("mouseReleased", to_x, to_y)

    def screenshot(self, path):
        with open(path, "wb") as out:
            out.write(base64.b64decode(self.call("Page.captureScreenshot", format="png")["data"]))
