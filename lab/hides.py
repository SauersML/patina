import re, subprocess, sys, time
out = sys.argv[1]
for way in ["hide", "out", "out+flush", "clear+flush", "hide+flush", "out+hide+flush", "out+flush+deactivate", "out+accessory+flush", "out+flush+hide+loop", "hide+loop"]:
    for _ in range(2):
        it = subprocess.Popen([out, way], stdout=subprocess.PIPE, text=True)
        watch = subprocess.Popen([out, "watch", str(it.pid)], stdout=subprocess.PIPE, text=True)
        said = it.stdout.readline()
        time.sleep(1)
        front = subprocess.run(["lsappinfo", "info", "-only", "name", subprocess.run(["lsappinfo", "front"], capture_output=True, text=True).stdout.strip()],
                               capture_output=True, text=True).stdout.strip()
        it.wait()
        then, took = map(float, re.findall(r"[\d.e-]+", said.replace("then", "").replace("took", "")))
        gone, ended = map(float, re.findall(r"[\d.]+", watch.communicate()[0]))
        print(f"RESULT {way:24} window gone after {1000 * (gone - then) if gone else -1:6.0f} ms, program {1000 * (ended - then):6.0f} ms, "
              f"the call took {1000 * took:.0f} ms, in front a second later: {front}", flush=True)
