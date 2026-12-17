# Back to opening every recording again: the new test has to fail.
from pathlib import Path

p = Path("src/surface.rs")
s = p.read_text()
assert s.count("self.hand.again(&text)") == 2
p.write_text(s.replace("self.hand.again(&text)", "Hand::read(&text, self.path.parent())"))
