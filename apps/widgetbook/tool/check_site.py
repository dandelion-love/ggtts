"""Opens the built Widgetbook site in Chrome with every other host out of reach, and waits for its first frame (#1565).

Where Google's servers are blocked, Flutter's own default font never comes, and a site that needs it stays blank. The
addresses of all other hosts are mapped to one that never answers, as a block does.

    python3 tool/check_site.py build/web
"""

import functools
import http.server
import re
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

BASE = "/ggtts/"
SECONDS = 90
# Reserved for documentation (RFC 5737): nothing answers there.
NOWHERE = "192.0.2.1"
TELL = "<script>addEventListener('flutter-first-frame', () => fetch('/first-frame'))</script>"


class Site(http.server.SimpleHTTPRequestHandler):
    drawn: threading.Event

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

    def log_message(self, *_args) -> None:
        pass


def first_frame(site: Path, chrome: str = "google-chrome", seconds: float = SECONDS) -> bool:
    drawn = threading.Event()
    handler = type("Handler", (Site,), {"drawn": drawn})
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(handler, directory=str(site)))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        browser = subprocess.Popen(
            [chrome, "--headless=new", "--no-sandbox", "--no-first-run", "--no-proxy-server",
             "--remote-debugging-port=0", f"--user-data-dir={profile}", "--window-size=400,800",
             f"--host-resolver-rules=MAP * {NOWHERE}, EXCLUDE 127.0.0.1",
             f"http://127.0.0.1:{server.server_port}{BASE}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            return drawn.wait(seconds)
        finally:
            browser.kill()
            browser.wait()
            server.shutdown()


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
