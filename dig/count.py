"""Give patina's chorus a counter and a switch for its clamp (throwaway, never merged)."""
import sys
p = sys.argv[1] + "/src/chorus.rs"
s = open(p, encoding="utf-8").read()
def sub(a, b):
    global s
    assert s.count(a) == 1, (s.count(a), a)
    s = s.replace(a, b)
sub("    mix_heard: f32,\n}\n", "    mix_heard: f32,\n    count: Count,\n}\n")
sub("            mix_heard: 0.0,\n        }\n", "            mix_heard: 0.0,\n            count: Count::new(),\n        }\n")
sub("        if self.mode == ChorusMode::Off {\n            self.mix_heard +=", "        self.count.frames += 1;\n        if self.mode == ChorusMode::Off {\n            self.mix_heard +=")
sub("        (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))\n", """        self.count.see(left, right);
        if self.count.clamp {
            (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
        } else {
            (left, right)
        }
""")
s += """
struct Count { frames: u64, on: u64, over: u64, top: f32, per_s: Vec<u32>, clamp: bool }
impl Count {
    fn new() -> Self {
        Self { frames: 0, on: 0, over: 0, top: 0.0, per_s: vec![0; 3600], clamp: std::env::var("NOCLAMP").is_err() }
    }
    fn see(&mut self, l: f32, r: f32) {
        self.on += 1;
        let a = l.abs().max(r.abs());
        self.top = self.top.max(a);
        if a > 1.0 {
            self.over += 1;
            if let Some(n) = self.per_s.get_mut((self.frames / 48000) as usize) { *n += 1; }
        }
    }
}
impl Drop for Count {
    fn drop(&mut self) {
        if self.on > 0 {
            eprintln!("CHORUS {} {} {} {} {:?}", self.frames, self.on, self.over, self.top,
                self.per_s.iter().enumerate().filter(|p| *p.1 > 0).map(|p| (p.0, *p.1)).collect::<Vec<_>>());
        }
    }
}
"""
open(p, "w", encoding="utf-8").write(s)
