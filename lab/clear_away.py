# clear_away.py: lab only, on GitHub's Mac. Whose question from macOS stands on the screen, and a click on one of its buttons.
# A question stays there after its program has ended, and the next one waits behind it: so none may be left standing.
import re, subprocess, time
ASKS = 'process "UserNotificationCenter"'


def run(*words, limit=12):
    try:
        done = subprocess.run([str(w) for w in words], capture_output=True, text=True, timeout=limit)
        return done.returncode, (done.stdout + done.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "no answer"


def events(what):
    return run("osascript", "-e", f'tell application "System Events" to {what}')[1]


def question():
    """Its words, or None."""
    said = events(f"get value of every static text of window 1 of {ASKS}")
    return said if "would like" in said or "microphone" in said.lower() else None


def whose():
    said = question()
    return re.sub(r'^.*?[“"](.*?)[”"].*$', r"\1", said, flags=re.S) if said else None


def answer(no=True, hand=None):
    """Says no (or yes) to the question that stands there. How it went, or None if it's still there."""
    was = question()
    word = "Don’t Allow" if no else "Allow"
    for name in (word, word.replace("’", "'"), 1 if no else 2):
        button = f'button "{name}"' if isinstance(name, str) else f"button {name}"
        said = events(f"click {button} of window 1 of {ASKS}")
        time.sleep(0.7)
        if question() != was:
            return f"clicked {button}"
    if hand:
        run(hand, "down", 453 if no else 570, 293)
        run(hand, "up", 453 if no else 570, 293)
        time.sleep(0.7)
        if question() != was:
            return "clicked with the pointer"
    print("   nobody could click it:", said)


def clear(hand=None):
    """No question is left. Says how."""
    how = []
    for _ in range(6):
        if question() is None:
            return how
        done = answer(True, hand)
        if done is None:
            run("killall", "UserNotificationCenter")
            time.sleep(1)
            done = "ended macOS' own window for it"
        how.append(done)
    return how + ["AND STILL ONE"]
