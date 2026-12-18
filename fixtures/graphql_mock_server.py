import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def named(kind, name):
    return {"kind": kind, "name": name, "ofType": None}
def nonnull(of):
    return {"kind": "NON_NULL", "name": None, "ofType": of}
def listof(of):
    return {"kind": "LIST", "name": None, "ofType": of}

def field(name, tref, deprecated=False):
    return {"name": name, "description": None, "args": [], "type": tref,
            "isDeprecated": deprecated, "deprecationReason": "old" if deprecated else None}

def obj(name, fields):
    return {"kind": "OBJECT", "name": name, "description": None, "fields": fields,
            "inputFields": None, "interfaces": [], "enumValues": None, "possibleTypes": None}
def scalar(name):
    return {"kind": "SCALAR", "name": name, "description": None, "fields": None,
            "inputFields": None, "interfaces": None, "enumValues": None, "possibleTypes": None}

SCHEMA = {"data": {"__schema": {
    "queryType": {"name": "Query"}, "mutationType": None, "subscriptionType": None,
    "types": [
        obj("Query", [
            field("user", named("OBJECT", "User")),
            field("users", listof(named("OBJECT", "User"))),
            field("version", nonnull(named("SCALAR", "String"))),
            field("product", named("OBJECT", "Product")),
            field("legacyRoot", named("SCALAR", "String"), deprecated=True),
        ]),
        obj("User", [
            field("id", nonnull(named("SCALAR", "ID"))),
            field("name", named("SCALAR", "String")),
            field("email", named("SCALAR", "String")),
        ]),
        obj("Product", [
            field("id", nonnull(named("SCALAR", "ID"))),
            field("title", named("SCALAR", "String")),
            field("price", named("SCALAR", "Float")),
        ]),
        scalar("String"), scalar("ID"), scalar("Float"), scalar("Boolean"), scalar("Int"),
    ],
    "directives": []}}}

class H(BaseHTTPRequestHandler):
    def do_POST(self):
        n = int(self.headers.get("content-length", 0))
        self.rfile.read(n)
        body = json.dumps(SCHEMA).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass

ThreadingHTTPServer(("127.0.0.1", 8931), H).serve_forever()
