#!/usr/bin/env python3
"""Two throwaway islandmail nodes on two machines that find each other without an address.

  wire.py make DIR --a window --b lark,wren   once: DIR/a.key and DIR/b.key, one secret line each
  wire.py up WORK --key FILE                  on each machine: starts its node, returns once the other side is there
  wire.py down WORK                           stops that node and deletes WORK

After `up`, WORK/NAME/islandmail is the command `islandmail` for the agent NAME of this side.

Both nodes listen on this machine only (127.0.0.1) and call out to iroh's public relays, which carry encrypted traffic.
Nothing here prints a key, an address or a line of the node's log.
"""
import argparse
import base64
import hashlib
import importlib.util
import json
import os
import platform
import re
import shutil
import signal
import socket
import subprocess
import sys
import time
import urllib.request

RELEASE = "https://github.com/SauersML/islandmail/releases/download/v0.3.0/"
# The client is a little newer than the release: with it either side may start first.
CLIENT = "https://raw.githubusercontent.com/SauersML/islandmail/e4c91d65b6b8ec2e5d64f3211149914e72b14df6/clients/islandmail.py"
CLIENT_SUM = "b752fc14314015a99083399d5763e670b721389cf6a120c22ca26a8e882bf732"
PROGRAM = "islandmail-node-%s-%s" % ({"arm64": "aarch64", "AMD64": "x86_64"}.get(platform.machine(), platform.machine()),
                                     {"Darwin": "macos", "Linux": "linux"}.get(platform.system(), "?"))


def private(path, text, mode=0o600):
    with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, mode), "w") as f:
        f.write(text)


def fetch(folder, given):
    # The published program, checked against the release's own list, and the client; or the GIVEN files.
    for name, path in given.items():
        if path:
            shutil.copy(path, os.path.join(folder, name))
            os.chmod(os.path.join(folder, name), 0o700)
    if all(given.values()):
        return
    sums = dict(reversed(line.split()) for line in urllib.request.urlopen(RELEASE + "SHA256SUMS").read().decode().splitlines())
    for name, url, its_sum in (PROGRAM, RELEASE + PROGRAM, sums[PROGRAM]), ("islandmail.py", CLIENT, CLIENT_SUM):
        path = os.path.join(folder, name)
        if not os.path.exists(path):
            data = urllib.request.urlopen(url).read()
            if hashlib.sha256(data).hexdigest() != its_sum:
                sys.exit("%s is not what it should be" % name)
            with open(path, "wb") as f:
                f.write(data)
            os.chmod(path, 0o755)


def client(path):
    spec = importlib.util.spec_from_file_location("islandmail", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def make(a):
    os.makedirs(a.dir, mode=0o700, exist_ok=True)
    im = client(a.client)
    network, sides = im.b64u(os.urandom(32)), {"a": a.a.split(","), "b": a.b.split(",")}
    seeds = {s: os.urandom(32) for s in sides}
    nodes = [{"name": s, "key": "ed25519:" + im.b64u(im.ed25519_public(seeds[s])), "addrs": [], "names": sides[s]} for s in sides]
    for s, names in sides.items():
        agents = []
        for name in names:
            seed = os.urandom(32)
            agents.append({"name": name, "sub": "agent:" + name, "id": "ed25519:" + im.b64u(im.ed25519_public(seed)),
                           "seed": seed.hex(), "networks": [network]})
        side = {"network": network, "seed": seeds[s].hex(), "nodes": nodes, "agents": agents,
                "others": [n for t in sides if t != s for n in sides[t]]}
        private(os.path.join(a.dir, s + ".key"), base64.b64encode(json.dumps(side).encode()).decode())
    print("both keys are made")


def plain(log):
    # Only the words: whatever could be a key, an address or a path is left out.
    return re.sub(r"\S*[\d/@]\S*|\S{25,}", "...", re.sub(r"\x1b\[[0-9;]*m", "", log))


def free_port(kind):
    with socket.socket(socket.AF_INET, kind) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait(what, ready, seconds):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if ready():
                return
        except (OSError, ValueError):
            pass
        time.sleep(0.5)
    sys.exit("%s: not within %d s" % (what, seconds))


def up(a):
    start = time.time()
    with open(a.key) as f:
        side = json.loads(base64.b64decode(f.read()))
    work, port = os.path.abspath(a.work), free_port(socket.SOCK_STREAM)
    keys = os.path.join(work, "client", "identities")
    os.makedirs(keys, mode=0o700, exist_ok=True)
    fetch(work, {PROGRAM: a.node, "islandmail.py": a.client})
    for agent in side["agents"]:
        private(os.path.join(keys, agent["name"] + ".json"), json.dumps(agent))
        os.makedirs(os.path.join(work, agent["name"]), exist_ok=True)
        private(os.path.join(work, agent["name"], "islandmail"), "#!/bin/sh\nexport ISLANDMAIL_DIR='%s' ISLANDMAIL_URL=http://127.0.0.1:%d\nexec '%s' '%s' --as %s \"$@\"\n" % (
            os.path.join(work, "client"), port, sys.executable, os.path.join(work, "islandmail.py"), agent["name"]), 0o700)
    private(os.path.join(work, "node.seed"), side["seed"])
    private(os.path.join(work, "trust.json"), json.dumps({"v": 1, "network": side["network"], "seq": 1, "members": [], "nodes": side["nodes"]}))
    private(os.path.join(work, "node.json"), json.dumps({
        "data_dir": os.path.join(work, "data"), "identities_dir": keys, "api_listen": "127.0.0.1:%d" % port, "iroh_ip": "127.0.0.1",
        "iroh_port": free_port(socket.SOCK_DGRAM), "node_key_file": os.path.join(work, "node.seed"),
        "members_file": os.path.join(work, "trust.json"), "sync_secs": 5, "relay": ["n0"]}))
    log = os.fdopen(os.open(os.path.join(work, "node.log"), os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600), "a")
    node = subprocess.Popen([os.path.join(work, PROGRAM), "run", os.path.join(work, "node.json")], stdin=subprocess.DEVNULL,
                            stdout=log, stderr=log, start_new_session=True)
    private(os.path.join(work, "pid"), str(node.pid))
    os.environ.update(ISLANDMAIL_DIR=os.path.join(work, "client"), ISLANDMAIL_URL="http://127.0.0.1:%d" % port)
    im = client(os.path.join(work, "islandmail.py"))

    def runs():
        if node.poll() is not None:
            with open(os.path.join(work, "node.log")) as f:
                sys.exit("the node stopped at once:\n" + plain(f.read()[-1500:]))
        return urllib.request.urlopen("http://127.0.0.1:%d/api/node" % port, timeout=2).status == 200
    wait("the node starts", runs, 30)
    for agent in side["agents"]:
        im.api(im.load_identity(agent["name"]), "GET", "/api/me")
    print("this side's node runs after %.1f s" % (time.time() - start), flush=True)
    me = im.load_identity(side["agents"][0]["name"])

    def there():
        known = json.dumps(im.api(me, "GET", "/api/agents"))
        return all('"%s"' % name in known for name in side["others"])
    wait("the other side", there, a.wait)
    print("the other side is there after %.1f s: %s" % (time.time() - start, ", ".join(side["others"])))


def down(a):
    with open(os.path.join(a.work, "pid")) as f:
        pid = int(f.read())
    is_ours = os.path.abspath(a.work) in subprocess.run(["ps", "-o", "args=", "-p", str(pid)], capture_output=True, text=True).stdout
    if is_ours:
        os.kill(pid, signal.SIGTERM)
        for _ in range(50):
            time.sleep(0.2)
            if str(pid) not in subprocess.run(["ps", "-o", "pid=", "-p", str(pid)], capture_output=True, text=True).stdout.split():
                break
        else:
            sys.exit("the node still runs; nothing deleted")
    shutil.rmtree(a.work)
    print("the node is stopped and its folder gone")


ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
sub = ap.add_subparsers(required=True)
p = sub.add_parser("make")
p.add_argument("dir")
p.add_argument("--a", required=True)
p.add_argument("--b", required=True)
p.add_argument("--client", required=True, help="an islandmail.py")
p.set_defaults(fn=make)
p = sub.add_parser("up")
p.add_argument("work")
p.add_argument("--key", required=True)
p.add_argument("--node", help="this program instead of the published one")
p.add_argument("--client", help="this islandmail.py instead of the published one")
p.add_argument("--wait", type=int, default=900, help="seconds to wait for the other side")
p.set_defaults(fn=up)
p = sub.add_parser("down")
p.add_argument("work")
p.set_defaults(fn=down)
if __name__ == "__main__":
    os.umask(0o077)
    a = ap.parse_args()
    a.fn(a)
