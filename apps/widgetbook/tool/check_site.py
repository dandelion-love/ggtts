"""Opens the built Widgetbook site in Chrome with every other host out of reach, and waits for its first frame (#1565).

Every other host leads to a port that takes the connection and never answers, as a block often does. The check also
says how much the first frame needed, which is what a slow phone waits for.

    python3 tool/check_site.py build/web
"""

import functools
import gzip
import http.server
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

BASE = "/ggtts/"
SECONDS = 90
TELL = "<script>addEventListener('flutter-first-frame', () => fetch('/first-frame'))</script>"


class Site(http.server.SimpleHTTPRequestHandler):
    drawn: threading.Event
    sent: dict[str, int]

    def do_GET(self) -> None:
        if self.path == "/first-frame":
            self.drawn.set()
            self.send_response(204)
            self.end_headers()
        elif self.path.split("?")[0] == BASE:
            page = (Path(self.directory) / "index.html").read_text(encoding="utf-8")
            page = page.replace("<body>", "<body>" + TELL, 1).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(page)))
            self.end_headers()
            self.wfile.write(page)
        elif self.path.startswith(BASE):
            self.path = self.path[len(BASE) - 1:]
            super().do_GET()
        else:
            self.send_error(404)

    def copyfile(self, source, outputfile) -> None:
        data = source.read()
        outputfile.write(data)
        # GitHub Pages sends text and WebAssembly compressed.
        self.sent[self.path] = len(gzip.compress(data))

    def log_message(self, *_args) -> None:
        pass


def first_frame(site: Path, chrome: str = "google-chrome", seconds: float = SECONDS) -> bool:
    drawn = threading.Event()
    sent: dict[str, int] = {}
    handler = type("Handler", (Site,), {"drawn": drawn, "sent": sent})
    silent = socket.create_server(("127.0.0.1", 0), backlog=128)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(handler, directory=str(site)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        browser = subprocess.Popen(
            [chrome, "--headless=new", "--no-sandbox", "--no-first-run", "--no-proxy-server",
             "--remote-debugging-port=0", f"--user-data-dir={profile}", "--window-size=400,800",
             f"--host-resolver-rules=MAP * 127.0.0.1:{silent.getsockname()[1]}, EXCLUDE 127.0.0.1",
             f"http://127.0.0.1:{server.server_port}{BASE}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            start = time.monotonic()
            done = drawn.wait(seconds)
            print(f"{time.monotonic() - start:.1f} s, {sum(sent.values()) / 1e6:.1f} MB compressed:")
            for path, size in sorted(sent.items(), key=lambda item: -item[1])[:8]:
                print(f"  {size / 1e6:.2f} MB {path}")
            return done
        finally:
            browser.kill()
            browser.wait()
            server.shutdown()
            silent.close()


def main(site: Path) -> int:
    body = re.search(r"<body>(.*?)</body>", (site / "index.html").read_text(encoding="utf-8"), re.S)
    words = re.sub(r"<(script|style).*?</\1>|<[^>]+>", " ", body[1] if body else "", flags=re.S).split()
    if not words:
        print("the page says nothing while it loads")
    drawn = first_frame(site)
    print("first frame drawn" if drawn else f"nothing was drawn in {SECONDS} s with every other host out of reach")
    return 0 if words and drawn else 1


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1])))
