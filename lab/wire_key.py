#!/usr/bin/env python3
"""A new key for a machine that already runs, by way of a public repository. Only that machine can open it.

  wire_key.py ask WIRE               on that machine: makes a lock, keeps it in WIRE/lock, prints its public half
  wire_key.py seal KEY_FILE PUBLIC   here: prints KEY_FILE locked with PUBLIC (a file with what `ask` printed)
  wire_key.py take WIRE SEALED       on that machine: opens the file SEALED, puts the key into WIRE/key, forgets the lock
"""
import base64
import os
import sys

from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives.hashes import SHA256
from cryptography.hazmat.primitives.kdf.hkdf import HKDF


def cipher(shared, once, lock):
    return ChaCha20Poly1305(HKDF(SHA256(), 32, None, b"a wire's key for one machine" + once + lock).derive(shared))


def read(path):
    with open(path, "rb") as f:
        return f.read()


def write(path, data):
    os.umask(0o077)
    with open(path + "~", "wb") as f:
        f.write(data)
    os.replace(path + "~", path)


what, *rest = sys.argv[1:] or [""]
if what == "ask":
    lock = X25519PrivateKey.generate()
    write(rest[0] + "/lock", lock.private_bytes_raw())
    print(base64.b64encode(lock.public_key().public_bytes_raw()).decode())
elif what == "seal":
    lock = base64.b64decode(read(rest[1]).strip(), validate=True)
    once = X25519PrivateKey.generate()
    mine = once.public_key().public_bytes_raw()
    # (the key of ChaCha20 is used for this one message only, so the nonce may be zero)
    print(base64.b64encode(mine + cipher(once.exchange(X25519PublicKey.from_public_bytes(lock)), mine, lock).encrypt(bytes(12), read(rest[0]), None)).decode())
elif what == "take":
    lock, sealed = X25519PrivateKey.from_private_bytes(read(rest[0] + "/lock")), base64.b64decode(read(rest[1]).strip(), validate=True)
    key = cipher(lock.exchange(X25519PublicKey.from_public_bytes(sealed[:32])), sealed[:32], lock.public_key().public_bytes_raw()).decrypt(bytes(12), sealed[32:], None)
    write(rest[0] + "/key", key)
    os.unlink(rest[0] + "/lock")
    print("the new key is in place")
else:
    sys.exit(__doc__)
