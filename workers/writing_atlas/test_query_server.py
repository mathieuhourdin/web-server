import json
import threading
import unittest
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from query_server import DIMENSIONS, EncoderServer


class QueryServerTest(unittest.TestCase):
    def test_only_valid_queries_reach_the_encoder(self):
        received = []

        def encode(query):
            received.append(query)
            return [0.5] * DIMENSIONS

        with EncoderServer(("127.0.0.1", 0), encode) as server:
            base_url = f"http://127.0.0.1:{server.server_port}"
            thread = threading.Thread(target=server.serve_forever)
            thread.start()
            try:
                with urlopen(f"{base_url}/healthz", timeout=3) as response:
                    self.assertEqual(json.load(response), {"status": "ok"})

                def embed(inputs):
                    return urlopen(
                        Request(f"{base_url}/embed", data=json.dumps({"inputs": inputs}).encode()),
                        timeout=3,
                    )

                with embed(["  synthetic query  "]) as response:
                    self.assertEqual(json.load(response), [[0.5] * DIMENSIONS])
                for invalid in [[], ["   "], ["a", "b"], ["a" * 401], ["a\0b"]]:
                    with self.assertRaises(HTTPError) as error:
                        embed(invalid)
                    self.assertEqual(error.exception.code, 400)
                    error.exception.close()
                self.assertEqual(received, ["synthetic query"])
            finally:
                server.shutdown()
                thread.join()
