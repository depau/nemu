#!/usr/bin/env python3
"""Serves the folder $1 at http://localhost:$2 with the headers that Nemu needs: python3 serve.py FOLDER [8000]"""
import sys
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer


class Handler(SimpleHTTPRequestHandler):
    def __init__(self, *arguments):
        super().__init__(*arguments, directory=sys.argv[1])

    def end_headers(self):
        self.send_header("Cross-Origin-Opener-Policy", "same-origin")
        self.send_header("Cross-Origin-Embedder-Policy", "require-corp")
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()


ThreadingHTTPServer(("localhost", int(sys.argv[2]) if len(sys.argv) > 2 else 8000), Handler).serve_forever()
