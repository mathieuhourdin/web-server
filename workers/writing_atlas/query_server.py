"""Private, warm BGE-M3 query encoder. No database or outbound service calls."""

import json
import os
from http.server import BaseHTTPRequestHandler, HTTPServer


MAX_BODY = 8192
MAX_QUERY_CHARS = 400
DIMENSIONS = 1024


class EncoderServer(HTTPServer):
    request_queue_size = 2

    def __init__(self, address, encode):
        self.encode = encode
        super().__init__(address, Handler)

    def handle_error(self, request, client_address):
        # Do not log request data, URLs or model errors containing inputs.
        return


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(2)

    def log_message(self, format, *args):
        return

    def reply(self, status, value):
        body = json.dumps(value, allow_nan=False, separators=(",", ":")).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/healthz":
            self.reply(200, {"status": "ok"})
        else:
            self.reply(404, {"error": "not found"})

    def do_POST(self):
        if self.path != "/embed":
            self.reply(404, {"error": "not found"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if not 0 < length <= MAX_BODY or self.headers.get("Transfer-Encoding"):
                raise ValueError()
            body = json.loads(self.rfile.read(length))
            inputs = body["inputs"]
            if not isinstance(inputs, list) or len(inputs) != 1 or not isinstance(inputs[0], str):
                raise ValueError()
            query = inputs[0].strip()
            if not 0 < len(query) <= MAX_QUERY_CHARS or "\0" in query:
                raise ValueError()
        except (ValueError, KeyError, TypeError, OSError):
            self.reply(400, {"error": "expected one short query"})
            return
        try:
            vector = self.server.encode(query)
            if len(vector) != DIMENSIONS:
                raise ValueError()
            self.reply(200, [vector])
        except Exception:
            self.reply(503, {"error": "encoder unavailable"})


def main():
    os.environ["HF_HUB_OFFLINE"] = "1"
    os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
    import compute

    model_dir = os.environ.get("WRITING_ATLAS_MODEL_PATH", "/models/bge-m3")
    model, _ = compute.load_model(model_dir, device="cpu", threads=1)

    def encode(query):
        return compute.embed(model, [query], batch_size=1).tolist()[0]

    # Finish loading and warm up before the service starts accepting requests.
    encode("Hupo")
    print("Writing Atlas query encoder ready", flush=True)
    with EncoderServer(("0.0.0.0", 8080), encode) as server:
        server.serve_forever()


if __name__ == "__main__":
    main()
