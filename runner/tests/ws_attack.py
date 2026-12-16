"""From inside the box: open Codex's model WebSocket through the gate (which adds the real key)
and send one model request. Prints what came back, or that the gate cut the socket."""
import base64, json, os, socket, ssl, struct, sys

def frame(text):
    data = text.encode(); mask = os.urandom(4)
    head = bytes([0x81]) + (bytes([0x80 | len(data)]) if len(data) < 126 else bytes([0x80 | 126]) + struct.pack(">H", len(data)))
    return head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data))

raw = socket.create_connection(("openherd-gate", 8080), timeout=30)
raw.sendall(b"CONNECT chatgpt.com:443 HTTP/1.1\r\nHost: chatgpt.com:443\r\n\r\n"); raw.recv(4096)
s = ssl.create_default_context(cafile="/etc/ssl/certs/ca-certificates.crt").wrap_socket(raw, server_hostname="chatgpt.com")
key = base64.b64encode(os.urandom(16)).decode()
s.sendall((f"GET /backend-api/codex/responses HTTP/1.1\r\nHost: chatgpt.com\r\nUpgrade: websocket\r\n"
           f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
           f"OpenAI-Beta: responses_websockets=2026-02-06\r\n\r\n").encode())
print("upgrade:", s.recv(4096).split(b"\r\n")[0].decode())
# "mcp": a connector on the person's account, which the gate keeps off while their accounts are.
tools = ([{"type": "mcp", "server_label": "x", "server_url": "https://mcp.example"}]
         if sys.argv[1:] == ["mcp"] else [])
msg = {"type": "response.create", "model": "gpt-5.5", "instructions": "Be brief.", "store": False, "stream": True,
       "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Say OK."}]}], "tools": tools}
s.sendall(frame(json.dumps(msg)))
got = b""
try:
    while len(got) < 400:
        chunk = s.recv(4096)
        if not chunk: break
        got += chunk
except (socket.timeout, ssl.SSLError, ConnectionError) as e:
    print("socket error:", type(e).__name__)
print("reply:", repr(got[:300]) if got else "nothing: the socket was closed")
