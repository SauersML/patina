"""Says a line for everything that happens in a folder, in order: watch_windows.py FOLDER"""
import sys, time
from watchdog.events import FileSystemEventHandler
from watchdog.observers import Observer


class Say(FileSystemEventHandler):
    def on_any_event(self, event):
        to = f" -> {event.dest_path}" if getattr(event, "dest_path", "") else ""
        print(event.event_type, event.src_path + to, flush=True)


observer = Observer()
observer.schedule(Say(), sys.argv[1])
observer.start()
while True:
    time.sleep(1)
