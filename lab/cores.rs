
// A throwaway: what a card's three oscillators cost, silent ones and heard ones.
#[cfg(test)]
mod lab_cores {
    use super::*;
    use std::{hint::black_box, time::Instant};

    #[test]
    fn what_a_cards_oscillators_cost() {
        const N: usize = 100_000;
        for circuit in [CircuitModel::Moog, CircuitModel::Arp, CircuitModel::Digital] {
            for wave in [Waveform::Sawtooth, Waveform::Square, Waveform::Triangle, Waveform::Sine] {
                let ns = |others: f32| {
                    let mut v = Voice::new(48000.0, 0);
                    v.set_circuit(circuit);
                    v.set_waveform(wave);
                    for which in [1, 2] {
                        v.set_osc_waveform(which, wave);
                        v.set_osc_level(which, others);
                    }
                    v.trigger(57, 1.0, 0, None);
                    let mut best = f64::MAX;
                    for _ in 0..25 {
                        let t = Instant::now();
                        for _ in 0..N {
                            black_box(v.osc_core(black_box(1.0), black_box(0.5), black_box(0.001), 48000.0));
                        }
                        best = best.min(t.elapsed().as_nanos() as f64 / N as f64);
                    }
                    best
                };
                let (one, three) = (ns(0.0), ns(1.0));
                println!("cores {circuit:?} {wave:?}: one of three heard {one:.1} ns, all heard {three:.1} ns");
            }
        }
    }
}
