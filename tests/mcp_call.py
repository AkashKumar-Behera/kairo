"""Call kairo-mcp-laptop tools over stdio JSON-RPC: python tests/mcp_call.py tool '{"arg":1}' [tool '{...}' ...]"""
import sys as _s; _s.stdout.reconfigure(encoding="utf-8")
import json, subprocess, sys, time
exe = r"C:\Development\kairo\target\debug\kairo-mcp-laptop.exe"
p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
def rpc(i, method, params):
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n"); p.stdin.flush()
    return json.loads(p.stdout.readline())
rpc(0, "initialize", {"protocolVersion": "2025-06-18"})
a = sys.argv[1:]
for k in range(0, len(a), 2):
    t0 = time.time()
    r = rpc(k + 1, "tools/call", {"name": a[k], "arguments": json.loads(a[k + 1]) if k + 1 < len(a) else {}})["result"]
    text = r["content"][0]["text"]
    print(f"{a[k]} ({time.time()-t0:.2f}s) {'ERROR ' if r['isError'] else ''}{text[:600]}")
p.stdin.close(); p.wait()
