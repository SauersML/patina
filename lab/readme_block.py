"""Print the README's OSC example in one language, as a reader would copy it."""
import re, sys
osc = open("README.md").read().split("## 📡 OSC", 1)[1]
print(re.search(rf"```{sys.argv[1]}\n(.*?)```", osc, re.S).group(1))
