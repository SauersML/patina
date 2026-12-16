import socket, struct
text = lambda s: s.encode() + b"\0" * (4 - len(s) % 4)
note = text("/patina/say") + text(",sfff") + text("P-AH-T-IY1-N-AH.") + struct.pack(">fff", 45, 0.9, 0.8)
socket.socket(socket.AF_INET, socket.SOCK_DGRAM).sendto(note, ("127.0.0.1", 9000))
