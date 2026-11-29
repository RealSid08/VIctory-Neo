//! Opt-in accounting for host copies made while frames are prepared and landed.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    ShadowCardUpload = 0,
    TitleBuffer = 1,
    UploadFill = 2,
    TextureUpload = 3,
    PlacedBuffer = 4,
    BufferReadback = 5,
    TextureReadback = 6,
}

const KINDS: usize = 7;

struct Counter {
    copies: AtomicU64,
    bytes: AtomicU64,
    micros: AtomicU64,
}

impl Counter {
    const fn new() -> Self {
        Self {
            copies: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            micros: AtomicU64::new(0),
        }
    }

    fn load(&self) -> Sample {
        Sample {
            copies: self.copies.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            micros: self.micros.load(Ordering::Relaxed),
        }
    }

    fn replace(&self, value: Sample) -> Sample {
        Sample {
            copies: self.copies.swap(value.copies, Ordering::Relaxed),
            bytes: self.bytes.swap(value.bytes, Ordering::Relaxed),
            micros: self.micros.swap(value.micros, Ordering::Relaxed),
        }
    }
}

static TOTAL: [Counter; KINDS] = [const { Counter::new() }; KINDS];
static LAST: [Counter; KINDS] = [const { Counter::new() }; KINDS];

#[derive(Clone, Copy, Default)]
struct Sample {
    copies: u64,
    bytes: u64,
    micros: u64,
}

impl Sample {
    fn after(self, earlier: Self) -> Self {
        Self {
            copies: self.copies.saturating_sub(earlier.copies),
            bytes: self.bytes.saturating_sub(earlier.bytes),
            micros: self.micros.saturating_sub(earlier.micros),
        }
    }

    fn add(self, other: Self) -> Self {
        Self {
            copies: self.copies + other.copies,
            bytes: self.bytes + other.bytes,
            micros: self.micros + other.micros,
        }
    }

    fn mb(self) -> f64 {
        self.bytes as f64 / 1_048_576.0
    }

    fn ms(self) -> f64 {
        self.micros as f64 / 1_000.0
    }
}

/// Copy accounting (`VICTORY_COPY_TRACE=1`; off by default): every five
/// seconds, says the kinds, bytes and time of host copies, for that window
/// and since the start.
#[inline]
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_COPY_TRACE").is_some_and(|v| v == "1"))
}

/// Begins timing one copy only when the trace is on.
#[inline]
pub(crate) fn started() -> Option<Instant> {
    on().then(Instant::now)
}

/// Accounts for work which already has its elapsed time.
#[inline]
pub(crate) fn record(kind: Kind, copies: u64, bytes: usize, elapsed: Duration) {
    if copies == 0 || bytes == 0 || !on() {
        return;
    }
    record_on(kind, copies, bytes as u64, elapsed.as_micros() as u64);
}

/// Finishes a copy begun by [`started`].
#[inline]
pub(crate) fn finished(kind: Kind, copies: u64, bytes: usize, started: Option<Instant>) {
    let Some(started) = started else { return };
    if copies == 0 || bytes == 0 {
        return;
    }
    record_on(
        kind,
        copies,
        bytes as u64,
        started.elapsed().as_micros() as u64,
    );
}

fn record_on(kind: Kind, copies: u64, bytes: u64, micros: u64) {
    let counter = &TOTAL[kind as usize];
    counter.copies.fetch_add(copies, Ordering::Relaxed);
    counter.bytes.fetch_add(bytes, Ordering::Relaxed);
    counter.micros.fetch_add(micros, Ordering::Relaxed);
}

/// Logs the five-second window and cumulative totals. Called by the meter's
/// existing five-second diagnostics block.
pub(crate) fn line() {
    if !on() {
        return;
    }
    let total: [Sample; KINDS] = std::array::from_fn(|i| TOTAL[i].load());
    let window: [Sample; KINDS] =
        std::array::from_fn(|i| total[i].after(LAST[i].replace(total[i])));
    let sum =
        |samples: &[Sample; KINDS]| samples.iter().copied().fold(Sample::default(), Sample::add);
    let window_all = sum(&window);
    let total_all = sum(&total);
    let [wu, wc, wf, wt, wp, wb, wr] = window;
    let [tu, tc, tf, tt, tp, tb, tr] = total;
    tracing::info!(
        "copy trace, last 5 s: shadow/card-buffer uploads {} copies {:.1} MB {:.2} ms; title buffer copies {} copies {:.1} MB {:.2} ms; \
         upload-buffer fills {} copies {:.1} MB {:.2} ms; texture uploads {} copies {:.1} MB {:.2} ms; placed buffer copies {} copies {:.1} MB {:.2} ms; \
         buffer readbacks to title {} copies {:.1} MB {:.2} ms; texture readbacks to title {} copies {:.1} MB {:.2} ms; total {} copies {:.1} MB {:.2} ms; \
         since start: shadow/card-buffer uploads {} copies {:.1} MB {:.2} ms; title buffer copies {} copies {:.1} MB {:.2} ms; upload-buffer fills {} copies {:.1} MB {:.2} ms; \
         texture uploads {} copies {:.1} MB {:.2} ms; placed buffer copies {} copies {:.1} MB {:.2} ms; buffer readbacks to title {} copies {:.1} MB {:.2} ms; \
         texture readbacks to title {} copies {:.1} MB {:.2} ms; total {} copies {:.1} MB {:.2} ms",
        wu.copies,
        wu.mb(),
        wu.ms(),
        wc.copies,
        wc.mb(),
        wc.ms(),
        wf.copies,
        wf.mb(),
        wf.ms(),
        wt.copies,
        wt.mb(),
        wt.ms(),
        wp.copies,
        wp.mb(),
        wp.ms(),
        wb.copies,
        wb.mb(),
        wb.ms(),
        wr.copies,
        wr.mb(),
        wr.ms(),
        window_all.copies,
        window_all.mb(),
        window_all.ms(),
        tu.copies,
        tu.mb(),
        tu.ms(),
        tc.copies,
        tc.mb(),
        tc.ms(),
        tf.copies,
        tf.mb(),
        tf.ms(),
        tt.copies,
        tt.mb(),
        tt.ms(),
        tp.copies,
        tp.mb(),
        tp.ms(),
        tb.copies,
        tb.mb(),
        tb.ms(),
        tr.copies,
        tr.mb(),
        tr.ms(),
        total_all.copies,
        total_all.mb(),
        total_all.ms(),
    );
}
