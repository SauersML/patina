mod today;
mod whole;
mod plain;
mod early;
mod calm;
mod short;
macro_rules! each {
    ($x:ident, $f:ident, $r:ident, $q:ident, $o:ident, $s:ident) => {{
        {
            let mk = today::marks(&$x, 44100.0, &$f, &$r);
            let c = today::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = today::TimeMap::identity();
            $s("today", today::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = whole::marks(&$x, 44100.0, &$f, &$r);
            let c = whole::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = whole::TimeMap::identity();
            $s("whole", whole::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = plain::marks(&$x, 44100.0, &$f, &$r);
            let c = plain::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = plain::TimeMap::identity();
            $s("plain", plain::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = early::marks(&$x, 44100.0, &$f, &$r);
            let c = early::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = early::TimeMap::identity();
            $s("early", early::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = calm::marks(&$x, 44100.0, &$f, &$r);
            let c = calm::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = calm::TimeMap::identity();
            $s("calm", calm::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = short::marks(&$x, 44100.0, &$f, &$r);
            let c = short::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = short::TimeMap::identity();
            $s("short", short::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
    }};
}
