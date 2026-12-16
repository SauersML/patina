"""Takes the ear's own rough guess of each string's start out of a hear.rs, so that every string starts from its strum's time.   lone.py HEAR.rs"""
import sys

s = open(sys.argv[1]).read()
a = s.index("        // and when each of the new ones was struck\n")
b = s.index("        live = [keep, heard].concat();\n")
open(sys.argv[1], "w").write(s[:a] + s[b:])
