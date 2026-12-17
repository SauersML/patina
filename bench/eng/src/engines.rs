mod today;
mod free;
mod cap;
mod cap0;
mod cap200;
mod long;
mod calm;
mod calmer;
macro_rules! each {
    ($x:ident, $f:ident, $r:ident, $q:ident, $o:ident, $s:ident) => {{
        {
            let mk = today::marks(&$x, 44100.0, &$f, &$r);
            let c = today::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = today::TimeMap::identity();
            $s("today", today::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = free::marks(&$x, 44100.0, &$f, &$r);
            let c = free::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = free::TimeMap::identity();
            $s("free", free::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = cap::marks(&$x, 44100.0, &$f, &$r);
            let c = cap::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = cap::TimeMap::identity();
            $s("cap", cap::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = cap0::marks(&$x, 44100.0, &$f, &$r);
            let c = cap0::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = cap0::TimeMap::identity();
            $s("cap0", cap0::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = cap200::marks(&$x, 44100.0, &$f, &$r);
            let c = cap200::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = cap200::TimeMap::identity();
            $s("cap200", cap200::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = long::marks(&$x, 44100.0, &$f, &$r);
            let c = long::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = long::TimeMap::identity();
            $s("long", long::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = calm::marks(&$x, 44100.0, &$f, &$r);
            let c = calm::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = calm::TimeMap::identity();
            $s("calm", calm::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = calmer::marks(&$x, 44100.0, &$f, &$r);
            let c = calmer::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = calmer::TimeMap::identity();
            $s("calmer", calmer::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
    }};
}
