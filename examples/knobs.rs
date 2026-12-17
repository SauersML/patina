//! For each patch file: the knobs a song's track plays otherwise than the panel, because the patch doesn't name them.
use patina::song::{params_from_patch, PARAM_DEFS};
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let init = std::fs::read_to_string(format!("{dir}/init.patch")).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "patch")).collect();
    files.sort();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let (Ok(song), Ok(panel)) = (params_from_patch(&text), params_from_patch(&format!("{init}\n{text}"))) else {
            println!("{} | not read", f.display());
            continue;
        };
        let odd: Vec<String> = PARAM_DEFS
            .iter()
            .filter(|d| d.param.read(&song) != d.param.read(&panel))
            .map(|d| format!("{} song {:?} panel {:?}", d.name, d.param.read(&song), d.param.read(&panel)))
            .collect();
        println!("{} | {}", f.file_stem().unwrap().to_string_lossy(), odd.join(" | "));
    }
}
