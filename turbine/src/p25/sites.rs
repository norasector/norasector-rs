//! Each site gets its own control lock, band plan, grant timers and decoders.
//! Select PCM once, before the streamer and recorder see any audio.
use super::{Audio, RadioSystem, Receiver};
use std::collections::{HashMap, VecDeque};

struct Site {
    receiver: Receiver,
    audio: Vec<Audio>,
}
impl Site {
    fn process(&mut self, iq: &[u8], parallel: bool) {
        self.receiver.process(iq, &mut self.audio, parallel);
    }
}

pub(super) struct Pair {
    primary: Site,
    fallback: Site,
    selector: Selector,
}

impl Pair {
    pub(super) fn new(primary: Receiver, fallback: Receiver) -> Self {
        let selector = Selector::new(primary.band.rate);
        Self {
            primary: Site {
                receiver: primary,
                audio: vec![],
            },
            fallback: Site {
                receiver: fallback,
                audio: vec![],
            },
            selector,
        }
    }
}

impl RadioSystem for Pair {
    fn process(&mut self, iq: &[u8], out: &mut Vec<Audio>, parallel: bool) {
        if parallel {
            rayon::join(
                || self.primary.process(iq, true),
                || self.fallback.process(iq, true),
            );
        } else {
            self.primary.process(iq, false);
            self.fallback.process(iq, false);
        }
        let now = self.primary.receiver.now;
        self.selector.advance(now, out);
        for a in self.primary.audio.drain(..) {
            self.selector.primary(now, a, out);
        }
        for a in self.fallback.audio.drain(..) {
            self.selector.fallback(now, a);
        }
    }

    fn flush(&mut self, out: &mut Vec<Audio>) {
        self.selector.advance(u64::MAX, out);
    }

    fn report(&self) {
        for (role, site) in [("primary", &self.primary), ("fallback", &self.fallback)] {
            eprint!("site={role} ");
            site.receiver.report();
        }
    }
}

#[derive(PartialEq, Eq)]
enum Owner {
    Primary,
    Waiting,
    Fallback,
}

struct Route {
    owner: Owner,
    last: u64,
    delayed: VecDeque<(u64, Audio)>,
}

// Different sites may start the same transmission at slightly different
// times and discover the source ID late. Key by talkgroup within this system.
// Use the IQ clock so selection is identical during live and file reception.
struct Selector {
    routes: HashMap<u32, Route>,
    delay: u64,
    quiet: u64,
}
impl Selector {
    fn new(rate: u32) -> Self {
        Self {
            routes: HashMap::new(),
            delay: u64::from(rate) / 4, // 250 ms for primary audio to arrive
            quiet: u64::from(rate) * 3 / 5, // 600 ms without audio from the selected site
        }
    }

    fn advance(&mut self, now: u64, out: &mut Vec<Audio>) {
        self.routes.retain(|_, route| {
            while route.delayed.front().is_some_and(|(due, _)| *due <= now) {
                let (_, a) = route.delayed.pop_front().unwrap();
                if route.owner == Owner::Waiting {
                    debug!("P25 fallback selected tg={} frequency={}", a.group, a.freq);
                    route.owner = Owner::Fallback;
                }
                out.push(a);
            }
            now - route.last < self.quiet
        });
    }

    fn primary(&mut self, now: u64, audio: Audio, out: &mut Vec<Audio>) {
        let route = self.routes.entry(audio.group).or_insert_with(|| Route {
            owner: Owner::Primary,
            last: now,
            delayed: VecDeque::new(),
        });
        if route.owner == Owner::Fallback {
            return; // Already emitting the other copy. Avoid a mid-call splice.
        }
        route.delayed.clear();
        route.owner = Owner::Primary;
        route.last = now;
        out.push(audio);
    }

    fn fallback(&mut self, now: u64, audio: Audio) {
        let route = self.routes.entry(audio.group).or_insert_with(|| Route {
            owner: Owner::Waiting,
            last: now,
            delayed: VecDeque::new(),
        });
        if route.owner != Owner::Primary {
            route.last = now;
            // Keep the initial delay constant instead of dumping a backlog
            // onto the Opus queue when the decision window closes.
            route.delayed.push_back((now + self.delay, audio));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn clip(group: u32, freq: i64) -> Audio {
        Audio {
            system: 2508,
            group,
            src: if freq == 1 { 23 } else { 0 },
            freq,
            samples: vec![1.],
            ..Default::default()
        }
    }

    #[test]
    fn primary_preempts_delayed_copy_even_before_source_is_known() {
        let mut s = Selector::new(1000);
        let mut out = vec![];
        s.fallback(0, clip(1, 2));
        s.fallback(75, clip(1, 2));
        s.fallback(90, clip(2, 2)); // separate talkgroup
        s.advance(249, &mut out);
        assert!(out.is_empty());
        s.primary(249, clip(1, 1), &mut out);
        assert_eq!(out.len(), 1);
        s.fallback(250, clip(1, 2));
        s.advance(340, &mut out);
        s.advance(u64::MAX, &mut out);
        let tags: Vec<_> = out.iter().map(|a| (a.group, a.freq, a.src)).collect();
        assert_eq!(tags, [(1, 1, 23), (2, 2, 0)]);
        assert!(s.routes.is_empty());
    }

    #[test]
    fn fallback_has_constant_delay_and_holds_until_quiet() {
        let mut s = Selector::new(1000);
        let mut out = vec![];
        s.fallback(0, clip(7, 2));
        s.fallback(80, clip(7, 2));
        s.advance(250, &mut out);
        assert_eq!(out.len(), 1);
        s.primary(260, clip(7, 1), &mut out);
        s.advance(329, &mut out);
        assert_eq!(out.len(), 1);
        s.advance(330, &mut out);
        assert_eq!(out.len(), 2);
        s.advance(679, &mut out);
        s.primary(679, clip(7, 1), &mut out);
        s.advance(680, &mut out);
        s.primary(680, clip(7, 1), &mut out);
        assert_eq!(out.iter().map(|a| a.freq).collect::<Vec<_>>(), [2, 2, 1]);
    }

    #[test]
    fn duplicates_do_not_keep_a_dead_primary_selected_and_tail_is_flushed_once() {
        let mut s = Selector::new(1000);
        let mut out = vec![];
        s.primary(0, clip(2, 1), &mut out);
        s.fallback(0, clip(2, 2));
        s.fallback(590, clip(2, 2));
        s.advance(600, &mut out);
        s.fallback(600, clip(2, 2));
        s.advance(u64::MAX, &mut out);
        s.advance(u64::MAX, &mut out);
        assert_eq!(out.iter().map(|a| a.freq).collect::<Vec<_>>(), [1, 2]);
    }
}
