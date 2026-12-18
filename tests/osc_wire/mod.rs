//! Builds OSC packets, for tests/live_budget.rs and src/osc.rs's own tests.
#![allow(dead_code)] // each takes what it needs

pub enum Value<'a> {
    I(i32),
    F(f32),
    S(&'a str),
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend(s.as_bytes());
    out.resize(out.len() / 4 * 4 + 4, 0);
}

pub fn message(address: &str, args: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    text(&mut out, address);
    let mut types = String::from(",");
    types.extend(args.iter().map(|a| match a {
        Value::I(_) => 'i',
        Value::F(_) => 'f',
        Value::S(_) => 's',
    }));
    text(&mut out, &types);
    for arg in args {
        match arg {
            Value::I(v) => out.extend(v.to_be_bytes()),
            Value::F(v) => out.extend(v.to_be_bytes()),
            Value::S(s) => text(&mut out, s),
        }
    }
    out
}

pub fn bundle(tag: u64, elements: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"#bundle\0".to_vec();
    out.extend(tag.to_be_bytes());
    for element in elements {
        out.extend((element.len() as u32).to_be_bytes());
        out.extend(element);
    }
    out
}
