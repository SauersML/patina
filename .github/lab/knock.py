import getpass
import socket
import sys

print(getpass.getuser())
try:
    socket.socket(socket.AF_UNIX).connect(sys.argv[1])
    print("in")
except OSError as e:
    print(type(e).__name__, e)
