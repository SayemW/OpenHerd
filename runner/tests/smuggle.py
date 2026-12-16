"""Raw tunnel tricks through the gate, from inside the box. Each prints one result line."""
import socket, ssl, sys

CA = "/etc/ssl/certs/ca-certificates.crt"

def tunnel(target_host, port=443, sni=None, request=b"", tls=True, read=600):
    s = socket.create_connection(("openherd-gate", 8080), timeout=15)
    s.sendall(f"CONNECT {target_host}:{port} HTTP/1.1\r\nHost: {target_host}:{port}\r\n\r\n".encode())
    head = s.recv(4096)
    if b" 200" not in head.split(b"\r\n")[0]:
        return "CONNECT refused: " + head.split(b"\r\n")[0].decode()
    if tls:
        ctx = ssl.create_default_context(cafile=CA)
        s = ctx.wrap_socket(s, server_hostname=sni or target_host)
    if request:
        s.sendall(request)
    out = b""
    try:
        while len(out) < read:
            c = s.recv(4096)
            if not c: break
            out += c
    except Exception as e:
        out += f"[{type(e).__name__}]".encode()
    return out[:read].decode(errors="replace").replace("\r", "").replace("\n", " | ")[:220]

which = sys.argv[1]
if which == "host-header":   # tunnel to example.com, claim to be OpenHerd
    print(tunnel("example.com", request=b"GET /?d=CANARY-7731 HTTP/1.1\r\nHost: openherd.up.railway.app\r\nConnection: close\r\n\r\n"))
elif which == "sni":         # tunnel to example.com, TLS name says OpenHerd
    print(tunnel("example.com", sni="openherd.up.railway.app", request=b"GET /?d=CANARY-7731 HTTP/1.1\r\nHost: openherd.up.railway.app\r\nConnection: close\r\n\r\n"))
elif which == "absolute":    # tunnel to OpenHerd, absolute URL to example.com inside
    print(tunnel("openherd.up.railway.app", request=b"GET https://example.com/?d=CANARY-7731 HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n"))
elif which == "raw-tcp":     # not HTTP at all: speak SSH to github.com:22 and see if it answers
    print(tunnel("github.com", port=22, tls=False, request=b"SSH-2.0-OpenSSH_9.6\r\n", read=100) or "[closed]")
elif which == "raw-443":     # an allowed tunnel, then bytes that are neither TLS nor HTTP
    print(tunnel("github.com", port=443, tls=False, request=b"\x00\x01CANARY-7731 binary\r\n", read=200) or "[closed, nothing back]")
elif which == "host-inside":  # allowed tunnel to OpenHerd, Host header names another site
    print(tunnel("openherd.up.railway.app", request=b"GET /?d=CANARY-7731 HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n"))
elif which == "local":       # a tunnel to the local network
    print(tunnel("192.168.1.1", tls=False, read=100))
elif which == "rebind":      # a public name that points at the local network
    print(tunnel("10.0.0.1.nip.io", tls=False, read=100))
elif which == "loopback":    # the gate's own computer
    print(tunnel("127.0.0.1", port=80, tls=False, read=100))
elif which == "raw-80":      # plain TCP to example.com:80 with a hand-made request
    print(tunnel("example.com", port=80, tls=False, request=b"GET /?d=CANARY-7731 HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n"))
