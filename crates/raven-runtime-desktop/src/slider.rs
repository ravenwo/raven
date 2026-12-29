use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

const SETTLE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Thumb {
    Low,
    High,
}

pub type OnSlide = Arc<dyn Fn(f32, f32) + Send + Sync>;

#[derive(Clone, Copy, PartialEq)]
pub struct Held {
    pub at: (f32, f32),
    pub values: (f32, f32),
}

impl Held {
    pub fn at(scale: Scale, values: (f32, f32)) -> Self {
        let inside = |value: f32| value.clamp(scale.min, scale.max);
        let values = (inside(values.0), inside(values.1));
        Self {
            at: (scale.to_fraction(values.0), scale.to_fraction(values.1)),
            values,
        }
    }

    fn slid(self, scale: Scale, thumb: Thumb, range: bool, fraction: f32) -> Self {
        let value = scale.to_value(fraction.clamp(0.0, 1.0));
        let at = scale.to_fraction(value);
        let thumb = if range && self.values.0 >= self.values.1 {
            if value > self.values.1 {
                Thumb::High
            } else {
                Thumb::Low
            }
        } else {
            thumb
        };
        match (thumb, range) {
            (_, false) => Self {
                at: (at, at),
                values: (value, value),
            },
            (Thumb::Low, true) if value > self.values.1 => Self {
                at: (self.at.1, self.at.1),
                values: (self.values.1, self.values.1),
            },
            (Thumb::Low, true) => Self {
                at: (at, self.at.1),
                values: (value, self.values.1),
            },
            (Thumb::High, true) if value < self.values.0 => Self {
                at: (self.at.0, self.at.0),
                values: (self.values.0, self.values.0),
            },
            (Thumb::High, true) => Self {
                at: (self.at.0, at),
                values: (self.values.0, value),
            },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Scale {
    pub min: f32,
    pub max: f32,
    pub step: f32,
}

impl Scale {
    pub fn checked(min: f32, max: f32, step: f32) -> Option<Self> {
        let drawn =
            min.is_finite() && max.is_finite() && step.is_finite() && min < max && step >= 0.0;
        (drawn && raven_runtime::steps_fit(min, max, step)).then_some(Self { min, max, step })
    }

    fn span(self) -> f64 {
        let span = f64::from(self.max) - f64::from(self.min);
        if span == 0.0 { 1.0 } else { span }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction clamped between 0 and 1"
    )]
    pub fn to_fraction(self, value: f32) -> f32 {
        let min = f64::from(self.min);
        ((f64::from(value) - min) / self.span()).clamp(0.0, 1.0) as f32
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped between two f32 bounds, which the narrowing cannot round past"
    )]
    pub fn to_value(self, fraction: f32) -> f32 {
        let (min, max) = (f64::from(self.min), f64::from(self.max));
        let (low, high) = (min.min(max), max.max(min));
        let at = f64::from(fraction.clamp(0.0, 1.0));
        let value = f64::mul_add(1.0 - at, min, at * max);
        let value = if self.step > 0.0 {
            let step = f64::from(self.step);
            f64::mul_add(((value - min) / step).round(), step, min)
        } else {
            value
        };
        value.clamp(low, high) as f32
    }

    pub const fn bits(self) -> [u32; 3] {
        [self.min.to_bits(), self.max.to_bits(), self.step.to_bits()]
    }

    pub const fn shape(self, range: bool) -> Shape {
        Shape {
            scale: self.bits(),
            range,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub scale: [u32; 3],
    pub range: bool,
}

#[derive(Clone)]
pub struct Grab {
    pub page: u64,
    pub section: usize,
    pub node: u32,
    pub thumb: Thumb,
    pub shape: Shape,
    pub span: f32,
    pub scale: Scale,
    pub held: Held,
    pub on_slide: OnSlide,
}

struct Slide {
    grab: Grab,
    from: f32,
    held: Held,
    sent: (f32, f32),
    done: Option<Instant>,
    drawn: bool,
}

static SLIDE: Mutex<Option<Slide>> = Mutex::new(None);

fn slide() -> MutexGuard<'static, Option<Slide>> {
    SLIDE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn start(grab: Grab) {
    let Some(pointer) = raven_ui_desktop::pointer() else {
        return;
    };
    let held = grab.held;
    *slide() = Some(Slide {
        grab,
        from: pointer.x,
        held,
        sent: held.values,
        done: None,
        drawn: true,
    });
    crate::floating_panels::cancel_drag();
    crate::modal::refresh_overlays();
}

pub fn live(page: u64, section: usize, node: u32, shape: Shape) -> Option<Held> {
    let mut held = slide();
    let slide = held.as_mut().filter(|slide| {
        slide.grab.page == page && slide.grab.section == section && slide.grab.node == node
    })?;
    if slide.grab.shape != shape {
        *held = None;
        return None;
    }
    slide.drawn = true;
    let (at, done) = (slide.held, slide.done);
    drop(held);
    done.is_none_or(|done| done.elapsed() < SETTLE)
        .then_some(at)
}

pub fn sliding() -> bool {
    let held = slide();
    let found = held.as_ref().is_some_and(|slide| slide.done.is_none());
    drop(held);
    found
}

pub fn held() -> bool {
    slide().is_some()
}

pub fn step() -> bool {
    let mut guard = slide();
    let Some(live) = guard.as_mut() else {
        return false;
    };
    if let Some(done) = live.done {
        let settled = done.elapsed() >= SETTLE;
        if settled {
            *guard = None;
        }
        return !settled;
    }
    if !live.drawn {
        *guard = None;
        return false;
    }
    live.drawn = false;
    let Some(pointer) = raven_ui_desktop::pointer() else {
        live.done = Some(Instant::now());
        let (report, at) = (Arc::clone(&live.grab.on_slide), live.held.values);
        live.sent = at;
        drop(guard);
        crate::modal::page_work(move || report(at.0, at.1));
        return true;
    };
    let moved = (pointer.x - live.from) / live.grab.span.max(1.0);
    let grab = &live.grab;
    let start = match grab.thumb {
        Thumb::Low => grab.held.at.0,
        Thumb::High => grab.held.at.1,
    };
    if moved != 0.0 || live.held != grab.held {
        live.held = grab
            .held
            .slid(grab.scale, grab.thumb, grab.shape.range, start + moved);
    }
    let up = !pointer.primary_down;
    if up {
        live.done = Some(Instant::now());
    }
    if live.held.values != live.sent || up {
        live.sent = live.held.values;
        let (report, at) = (Arc::clone(&live.grab.on_slide), live.held.values);
        drop(guard);
        crate::modal::page_work(move || report(at.0, at.1));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{Held, Scale, Thumb};

    #[test]
    fn a_range_reports_its_untouched_end_as_held() {
        let scale = Scale::checked(0.0, 100.0, 10.0).expect("0 to 100 by 10");
        let given = Held::at(scale, (20.0, 54.0));
        assert_eq!(
            given.slid(scale, Thumb::Low, true, 0.3).values,
            (30.0, 54.0)
        );
        assert_eq!(
            given.slid(scale, Thumb::High, true, 0.8).values,
            (20.0, 80.0)
        );
        let pushed = Held::at(scale, (20.0, 56.0)).slid(scale, Thumb::Low, true, 0.56);
        assert_eq!(
            pushed.values,
            (56.0, 56.0),
            "a low end pushed into the high one stops on it"
        );
        assert_eq!(
            pushed.slid(scale, Thumb::High, true, 0.8).values,
            (56.0, 80.0)
        );
        let past = Held::at(scale, (20.0, 1000.0));
        assert_eq!(
            past.slid(scale, Thumb::Low, true, 0.3).values,
            (30.0, 100.0)
        );
        let bottom = Held::at(scale, (0.0, 0.0));
        assert_eq!(
            bottom.slid(scale, Thumb::Low, true, 0.3).values,
            (0.0, 30.0)
        );
        let top = Held::at(scale, (100.0, 100.0));
        assert_eq!(
            top.slid(scale, Thumb::High, true, 0.3).values,
            (30.0, 100.0)
        );
    }

    #[test]
    fn a_checked_scale_reports_inside_its_bounds() {
        let wide = Scale::checked(f32::from_bits(0x73C0_0000), f32::MAX, 0.0).unwrap();
        assert_eq!(wide.to_value(1.0).to_bits(), f32::MAX.to_bits());
        assert!(wide.to_value(0.5).is_finite());
        assert_eq!(wide.to_value(0.0).to_bits(), 0x73C0_0000);
        let stepped = Scale::checked(0.0, 100.0, 10.0).unwrap();
        assert_eq!((stepped.to_value(0.0), stepped.to_value(1.0)), (0.0, 100.0));
        let lost = Scale::checked(-16_777_216.0, 1.0, 1.0).unwrap();
        assert_eq!(
            (lost.to_value(0.0), lost.to_value(1.0)),
            (-16_777_216.0, 1.0)
        );
        assert_eq!(
            lost.to_value(lost.to_fraction(0.0)).to_bits(),
            0.0_f32.to_bits()
        );
        let far = Scale::checked(-f32::MAX, 1.0, 0.0).unwrap();
        assert_eq!((far.to_value(0.0), far.to_value(1.0)), (-f32::MAX, 1.0));
    }

    #[test]
    fn a_step_that_does_not_divide_the_span_is_refused() {
        assert!(Scale::checked(0.0, 7.0, 3.0).is_none());
        assert!(Scale::checked(0.0, 1.0, 5.0).is_none());
        assert!(Scale::checked(0.0, 9.0, 3.0).is_some());
        assert!(Scale::checked(0.0, 2_000_001.0, 10.0).is_none());
        assert!(Scale::checked(0.0, 2_000_000.0, 10.0).is_some());
        assert!(Scale::checked(0.0, 7.0, 0.0).is_some());
        let tenths = Scale::checked(0.0, 1.0, 0.1).expect("0.1 divides 1");
        assert_eq!(tenths.to_value(1.0).to_bits(), 1.0_f32.to_bits());
        let below = Scale::checked(-1.0, 0.0, 0.1).expect("0.1 divides -1 to 0");
        assert_eq!(below.to_value(1.0).to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_drawn_thumb_reports_the_value_it_was_drawn_from() {
        let scale = |min: f32, max: f32, step: f32| {
            Scale::checked(min, max, step).expect("a scale a page can draw")
        };
        for scale in [
            scale(0.0, 100.0, 1.0),
            scale(50.0, 200.0, 25.0),
            scale(-1.0, 1.0, 0.25),
            scale(0.0, 9.0, 3.0),
            scale(0.0, 100.0, 0.0),
        ] {
            assert_eq!(scale.to_value(1.0).to_bits(), scale.max.to_bits());
            for tick in 0..=40u8 {
                let fraction = f32::from(tick) / 40.0;
                let drawn = scale.to_fraction(scale.to_value(fraction));
                assert!(
                    (scale.to_value(drawn) - scale.to_value(fraction)).abs() < 1.0e-4,
                    "{fraction} drawn at {drawn}, which reports {}",
                    scale.to_value(drawn)
                );
            }
        }
    }
}
