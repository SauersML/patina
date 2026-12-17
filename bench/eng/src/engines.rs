mod today;
mod free;
mod bare;
mod half;
mod halfbare;
mod third;
mod most;
mod cap0;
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
            let mk = bare::marks(&$x, 44100.0, &$f, &$r);
            let c = bare::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = bare::TimeMap::identity();
            $s("bare", bare::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = half::marks(&$x, 44100.0, &$f, &$r);
            let c = half::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = half::TimeMap::identity();
            $s("half", half::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = halfbare::marks(&$x, 44100.0, &$f, &$r);
            let c = halfbare::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = halfbare::TimeMap::identity();
            $s("halfbare", halfbare::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = third::marks(&$x, 44100.0, &$f, &$r);
            let c = third::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = third::TimeMap::identity();
            $s("third", third::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = most::marks(&$x, 44100.0, &$f, &$r);
            let c = most::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = most::TimeMap::identity();
            $s("most", most::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
        {
            let mk = cap0::marks(&$x, 44100.0, &$f, &$r);
            let c = cap0::Controls { ratio: &$q, formant: &$o, gain: &$o };
            let map = cap0::TimeMap::identity();
            $s("cap0", cap0::render(&[&$x], &mk, &map, $x.len(), &c).remove(0));
        }
    }};
}
