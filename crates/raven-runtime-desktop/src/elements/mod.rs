#[cfg(not(all(windows, target_arch = "x86_64")))]
macro_rules! hook {
    ($what:literal, $run:expr) => {{
        unsafe extern "C-unwind" fn detour(
            x0: usize,
            x1: usize,
            x2: usize,
            x3: usize,
            x4: usize,
            x5: usize,
            x6: usize,
            x7: usize,
            d0: f64,
            d1: f64,
            d2: f64,
            d3: f64,
            d4: f64,
            d5: f64,
            d6: f64,
            d7: f64,
        ) -> usize {
            let call = $crate::elements::Call {
                x: [x0, x1, x2, x3, x4, x5, x6, x7],
                d: [d0, d1, d2, d3, d4, d5, d6, d7],
            };
            unsafe { $run(call) }
        }
        $crate::elements::Hook {
            what: $what,
            detour,
            original: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            inline: std::sync::Mutex::new(None),
        }
    }};
}

#[cfg(all(windows, target_arch = "x86_64"))]
macro_rules! hook {
   ($what:literal, $run:expr) => {{
      unsafe extern "C-unwind" fn run(call: &$crate::elements::Call) -> usize {
         unsafe { $run(*call) }
      }
      #[unsafe(naked)]
      unsafe extern "C" fn detour() {
         core::arch::naked_asm!(
            "lea rax, [rip + {run}]",
            "jmp {enter}",
            run = sym run,
            enter = sym $crate::elements::win64::enter,
         );
      }
      $crate::elements::Hook {
         what: $what,
         detour,
         original: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
         inline: std::sync::Mutex::new(None),
      }
   }};
}

mod layout;
mod paint;
mod path;
#[cfg(all(windows, target_arch = "x86_64"))]
mod win64;

use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::c_void,
    fs,
    ops::Deref,
    panic::{self, AssertUnwindSafe},
    path::Path,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc, Mutex, Once, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    time::Duration,
};

use raven_hook::{Hook as _, Inline, image::Image};
use raven_sigs::{
    index::Isa,
    locate::{
        elements::{ElementLayout, ElementStyles, NodeLayout},
        elements_target,
        gpui_layout::GpuiLayout,
        paint::Paints,
        svg::SvgLayout,
    },
};
use raven_themes::{
    Color, ThemeMode,
    elements::{
        Elements, Face, Sheet, Src,
        props::{Len, Prop},
        selector::Target,
    },
};

use crate::{gpui_font::Handed, mana_theme::color_to_hsla, notices};

struct Found {
    layout: ElementLayout,
    styles: ElementStyles,
    gpui: &'static GpuiLayout,
    paints: Paints,
    nodes: NodeLayout,
    svg: SvgLayout,
    names: path::Names,
}

impl Found {
    unsafe fn stack(&self, window: usize) -> Option<path::Stack<'_>> {
        (window != 0).then(|| unsafe {
            path::Stack::of(window as *const u8, &self.layout.id_stack, &self.names)
        })?
    }
}

static FOUND: OnceLock<Found> = OnceLock::new();
static OFF: Mutex<Option<String>> = Mutex::new(None);
static RECORDING: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<BTreeMap<Vec<String>, u64>> = Mutex::new(BTreeMap::new());
const MOST_SEEN: usize = 4096;
static LIT: Mutex<Option<Vec<String>>> = Mutex::new(None);
static LIGHTING: AtomicBool = AtomicBool::new(false);
static LIT_CHANGED: AtomicBool = AtomicBool::new(false);
static PUBLISHED: Mutex<Published> = Mutex::new(Published {
    read: None,
    elements: None,
    fonts: Vec::new(),
    new: false,
});

struct Published {
    read: Option<Arc<Elements>>,
    elements: Option<Arc<Elements>>,
    fonts: Fonts,
    new: bool,
}

type Fonts = Vec<(String, Vec<String>)>;

thread_local! {
   static IN_EFFECT: RefCell<Option<Rc<InEffect>>> = const { RefCell::new(None) };
   static FLUSHED: RefCell<Flushed> = RefCell::default();
}

#[derive(serde::Serialize)]
pub struct Recorded {
    pub supported: bool,
    pub recording: bool,
    pub lit: Option<Vec<String>>,
    pub elements: Vec<SeenId>,
}

#[derive(serde::Serialize)]
pub struct SeenId {
    pub id: String,
    pub path: Vec<String>,
    pub count: u64,
}

pub fn record(on: bool, reset: bool) -> Recorded {
    if reset {
        SEEN.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
    RECORDING.store(on, Ordering::Release);
    crate::mana_theme::request_apply();
    recorded()
}

pub fn light(lit: Option<Vec<String>>) -> Recorded {
    let lit = lit.filter(|path| !path.is_empty());
    LIGHTING.store(lit.is_some(), Ordering::Release);
    *LIT.lock().unwrap_or_else(PoisonError::into_inner) = lit;
    LIT_CHANGED.store(true, Ordering::Release);
    crate::mana_theme::request_apply();
    recorded()
}

pub fn recorded() -> Recorded {
    let mut elements = SEEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|(path, &count)| SeenId {
            id: path.last().cloned().unwrap_or_default(),
            path: path.clone(),
            count,
        })
        .collect::<Vec<_>>();
    elements.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.path.cmp(&b.path)));
    Recorded {
        supported: FOUND.get().is_some()
            && OFF.lock().unwrap_or_else(PoisonError::into_inner).is_none(),
        recording: RECORDING.load(Ordering::Acquire),
        lit: LIT.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        elements,
    }
}

fn inspecting() -> bool {
    (RECORDING.load(Ordering::Acquire) || LIGHTING.load(Ordering::Acquire))
        && OFF.lock().unwrap_or_else(PoisonError::into_inner).is_none()
}

fn seen(path: &[&[u8]]) -> bool {
    let lit = LIGHTING.load(Ordering::Acquire)
        && LIT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|lit| {
                lit.len() == path.len()
                    && lit
                        .iter()
                        .zip(path)
                        .all(|(lit, name)| lit.as_bytes() == *name)
            });
    if RECORDING.load(Ordering::Acquire) {
        let path = path
            .iter()
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect::<Vec<_>>();
        let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = seen.get_mut(&path) {
            *count += 1;
        } else if seen.len() < MOST_SEEN {
            seen.insert(path, 1);
        }
    }
    lit
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
    if !elements_target(Isa::HOST, image.format) {
        *OFF.lock().unwrap_or_else(PoisonError::into_inner) =
            Some("element rules need macOS on Apple silicon or x86-64 Linux or Windows".to_owned());
        return;
    }
    let found = (|| {
        let layout = crate::located::ELEMENT_LAYOUT.get(ix)?;
        Ok::<_, String>(Found {
            layout,
            styles: crate::located::ELEMENT_STYLES.get(ix)?,
            gpui: crate::gpui::layout().ok_or("GPUI layouts did not decode")?,
            paints: crate::located::ELEMENT_PAINTS.get(ix)?,
            nodes: crate::located::ELEMENT_NODES.get(ix)?,
            svg: crate::located::ELEMENT_SVG.get(ix)?,
            names: path::Names::new(layout.names, image),
        })
    })();
    let found = found.and_then(|found| {
        let outside = found
            .targets()
            .into_iter()
            .find(|&target| !image.is_code(target));
        outside.map_or(Ok(found), |target| {
            Err(format!("{target:#x} is not in Discord's code"))
        })
    });
    match found {
        Ok(found) => {
            let _ = FOUND.set(found);
        }
        Err(err) => off(err),
    }
}

impl Found {
    const fn targets(&self) -> [usize; 7] {
        [
            self.layout.div_layout,
            self.nodes.request,
            self.svg.layout,
            self.paints.glyph,
            self.paints.image,
            self.paints.svg,
            self.paints.quad,
        ]
    }
}

fn hooks(sheet: Option<&Sheet>) -> [(&'static Hook, bool); 7] {
    let ending = |target| sheet.is_some_and(|sheet| sheet.index.any_ending_in(target));
    let [glyph, picture, svg, quad] = &paint::HOOKS;
    [
        (&layout::DIV, sheet.is_some_and(lays_out) || inspecting()),
        (
            &layout::NODE,
            ending(Target::Node) || sheet.is_some_and(paints_px),
        ),
        (&layout::SVG, ending(Target::Svg)),
        (glyph, ending(Target::Text)),
        (picture, ending(Target::Image)),
        (svg, ending(Target::Icon)),
        (quad, ending(Target::Box)),
    ]
}

fn sync(sheet: Option<&Sheet>) {
    let Some(found) = FOUND.get() else {
        return;
    };
    let mut changed = Vec::new();
    for ((hook, wanted), target) in hooks(sheet).into_iter().zip(found.targets()) {
        match hook.set(target, wanted) {
            Ok(false) => {}
            Ok(true) => {
                let way = if wanted { "in" } else { "out" };
                changed.push(format!("{} {target:#x} {way}", hook.what));
            }
            Err(err) if wanted => {
                off(format!("{} did not hook: {err}", hook.what));
                return sync(None);
            }
            Err(err) => log::warn!("element rules: {} did not come out: {err}", hook.what),
        }
    }
    if !changed.is_empty() {
        log::info!("element rules: hooks {}", changed.join(", "));
    }
}

fn paints_px(sheet: &Sheet) -> bool {
    sheet.rules.iter().any(|rule| {
        matches!(rule.target(), Target::Box | Target::Icon | Target::Image)
            && rule
                .props
                .iter()
                .any(|prop| matches!(prop, Prop::Edge(_, _, Len::Px(_))))
    })
}

fn off(why: String) {
    let mut off = OFF.lock().unwrap_or_else(PoisonError::into_inner);
    if off.is_some() {
        return;
    }
    log::warn!("element rules: off for this run: {why}");
    *off = Some(why);
    drop(off);
    let _ = IN_EFFECT.try_with(RefCell::take);
    crate::mana_theme::request_apply();
}

fn tell(why: &str) {
    static TOLD: Once = Once::new();
    TOLD.call_once(|| {
        let body = format!("{why}. The theme's colors still apply.");
        let _ = std::thread::Builder::new().spawn(move || {
            let notice = notices::Notice::plain("Raven", "Element rules are off", Some(&body));
            notices::show_when_ready(notice, Duration::from_secs(30));
        });
    });
}

fn guard(what: &str, work: impl FnOnce()) {
    if panic::catch_unwind(AssertUnwindSafe(work)).is_err() {
        off(format!("a panic while {what}"));
    }
}

pub fn apply(elements: Option<&Arc<Elements>>, file: &str, home: Option<&Path>) {
    let mut published = PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
    if published.read.as_ref() == elements {
        return;
    }
    published.read = elements.cloned();
    for problem in elements.iter().flat_map(|elements| &elements.problems) {
        let from = if problem.text == 0 { file } else { "quick CSS" };
        log::warn!("element rules: {from}: {problem}");
    }
    let elements = elements.filter(|elements| !elements.is_empty());
    if published.elements.as_ref() == elements {
        return;
    }
    published.elements = elements.cloned();
    published.fonts = Vec::new();
    published.new = true;
    drop(published);
    let Some(elements) = elements.filter(|elements| {
        elements
            .faces
            .iter()
            .any(|face| matches!(face.src, Src::Url(_)))
    }) else {
        return;
    };
    let (elements, file, home) = (
        Arc::clone(elements),
        file.to_owned(),
        home.map(Path::to_owned),
    );
    let read = move || {
        let fonts = fonts(&elements.faces, &file, home.as_deref());
        let mut published = PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
        if published
            .elements
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, &elements))
        {
            published.fonts = fonts;
            published.new = true;
            drop(published);
            crate::mana_theme::request_apply();
        }
    };
    if cfg!(test) {
        read();
    } else if let Err(err) = std::thread::Builder::new()
        .name("raven-fonts".into())
        .spawn(read)
    {
        log::warn!("element rules: no thread to read a theme's fonts: {err}");
    }
}

fn fonts(faces: &[Face], file: &str, home: Option<&Path>) -> Fonts {
    let themes = home.map(|home| home.join("themes"));
    let contained = |url: &str| {
        let themes = themes.as_deref()?;
        let path = fs::canonicalize(themes.join(url)).ok()?;
        path.starts_with(fs::canonicalize(themes).ok()?)
            .then_some(path)
    };
    let families = |url: &str| {
        let path =
            contained(url).ok_or_else(|| format!("no font file {url} in the themes folder"))?;
        crate::gpui_font::load(&path)
    };
    faces
        .iter()
        .filter_map(|face| {
            let Src::Url(url) = &face.src else {
                return None;
            };
            families(url)
                .inspect_err(|err| log::warn!("element rules: {file}: line {}: {err}", face.line))
                .ok()
                .map(|families| (url.clone(), families))
        })
        .collect()
}

pub fn flush(mode: ThemeMode) -> bool {
    FLUSHED
        .try_with(|flushed| flushed.borrow_mut().flush(mode))
        .unwrap_or(false)
}

#[derive(Default)]
struct Flushed {
    elements: Option<Arc<Elements>>,
    fonts: Fonts,
    showing: Option<(Arc<Elements>, ThemeMode)>,
    generation: u64,
    recording: bool,
}

impl Flushed {
    fn flush(&mut self, mode: ThemeMode) -> bool {
        let taken = {
            let mut published = PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut published.new)
                .then(|| (published.elements.clone(), published.fonts.clone()))
        };
        let taken = taken.is_some_and(|(elements, fonts)| {
            (self.elements, self.fonts) = (elements, fonts);
            self.fonts(self.elements.as_deref())
        });
        let handed = match crate::gpui_font::add_loaded() {
            Handed::Taken => true,
            Handed::Later => {
                crate::mana_theme::request_apply();
                false
            }
            Handed::Nothing => false,
        };
        let fonts = taken || handed;
        let why = OFF.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let (Some(why), Some(elements)) = (&why, &self.elements)
            && !(elements.dark.rules.is_empty() && elements.light.rules.is_empty())
        {
            tell(why);
        }
        let showing = self.elements.clone().filter(|_| why.is_none());
        let same = match (&self.showing, &showing) {
            (Some((before, was)), Some(now)) => Arc::ptr_eq(before, now) && *was == mode,
            (None, None) => true,
            _ => false,
        };
        let recording = inspecting();
        let lit = LIT_CHANGED.swap(false, Ordering::AcqRel);
        if same {
            if recording != self.recording {
                self.recording = recording;
                sync(sheet(|_| true).as_deref().map(Deref::deref));
            }
            return fonts || lit;
        }
        self.recording = recording;
        self.generation += 1;
        let generation = self.generation;
        let repaint = fonts || self.showing.is_some() || showing.is_some();
        self.showing = showing.clone().map(|elements| (elements, mode));
        IN_EFFECT.set(showing.map(|elements| {
            Rc::new(InEffect {
                elements,
                mode,
                generation,
            })
        }));
        let now = sheet(|_| true);
        sync(now.as_deref().map(Deref::deref));
        repaint
    }

    fn fonts(&self, elements: Option<&Elements>) -> bool {
        let Some(elements) = elements else {
            return crate::gpui_font::set_theme([]).0;
        };
        let in_file = |url: &str| {
            self.fonts
                .iter()
                .find(|(known, _)| known == url)
                .map(|(_, families)| families)
        };
        let installed = std::cell::OnceCell::new();
        let missing = |family: &str| {
            let mut urls = elements
                .faces
                .iter()
                .filter_map(|face| match &face.src {
                    Src::Url(url) if face.family.eq_ignore_ascii_case(family) => Some(url),
                    Src::Url(_) | Src::Local(_) => None,
                })
                .peekable();
            urls.peek().is_some()
                && urls.all(|url| in_file(url).is_none())
                && !installed
                    .get_or_init(crate::gpui_font::families)
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(family))
        };
        let named = elements.faces.iter().filter_map(|face| {
            let family = match &face.src {
                Src::Local(family) if missing(family) => return None,
                Src::Local(family) => family,
                Src::Url(url) => {
                    let families = in_file(url)?;
                    if families.contains(&face.family) {
                        return None;
                    }
                    match families.as_slice() {
                        [only] if crate::gpui_font::is_discords(&face.family) => only,
                        _ => {
                            let holds = families.join(", ");
                            log::warn!(
                                "element rules: line {}: {url} holds {holds}, not {}",
                                face.line,
                                face.family
                            );
                            return None;
                        }
                    }
                }
            };
            (*family != face.family).then_some((face.family.as_str(), family.as_str()))
        });
        let (changed, unknown) = crate::gpui_font::set_theme(named);
        for name in unknown {
            log::warn!(
                "element rules: @font-face for {name}: only Discord's families take another"
            );
        }
        changed
    }
}

#[cfg(not(all(windows, target_arch = "x86_64")))]
type PassFn = unsafe extern "C-unwind" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
    f64,
) -> usize;
#[cfg(all(windows, target_arch = "x86_64"))]
type PassFn = unsafe extern "C" fn();

const FLOATS: usize = if cfg!(all(windows, target_arch = "x86_64")) {
    4
} else {
    8
};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
struct Call {
    x: [usize; 8],
    d: [f64; FLOATS],
}

impl Call {
    fn float(&self, index: usize, ints: usize) -> f32 {
        let at = if cfg!(all(windows, target_arch = "x86_64")) {
            index + ints
        } else {
            index
        };
        let bits = self
            .d
            .get(at)
            .map_or_else(|| self.x.get(at).map_or(0, |&x| x as u64), |d| d.to_bits());
        f32::from_bits(u32::try_from(bits & u64::from(u32::MAX)).unwrap_or(0))
    }

    fn int(&self, index: usize, floats: usize) -> usize {
        let at = if cfg!(all(windows, target_arch = "x86_64")) {
            index + floats
        } else {
            index
        };
        self.x.get(at).copied().unwrap_or(0)
    }

    unsafe fn invoke(&self, target: PassFn) -> usize {
        #[cfg(all(windows, target_arch = "x86_64"))]
        return unsafe { win64::forward(target, self) };
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        {
            let Self {
                x: [x0, x1, x2, x3, x4, x5, x6, x7],
                d: [d0, d1, d2, d3, d4, d5, d6, d7],
            } = *self;
            unsafe {
                target(
                    x0, x1, x2, x3, x4, x5, x6, x7, d0, d1, d2, d3, d4, d5, d6, d7,
                )
            }
        }
    }
}

struct Hook {
    what: &'static str,
    detour: PassFn,
    original: AtomicPtr<c_void>,
    inline: Mutex<Option<Inline>>,
}

impl Hook {
    unsafe fn pass(&self, call: &Call) -> usize {
        let original = self.original.load(Ordering::Acquire);
        let original = unsafe { std::mem::transmute::<*mut c_void, PassFn>(original) };
        unsafe { call.invoke(original) }
    }

    fn set(&'static self, target: usize, wanted: bool) -> Result<bool, String> {
        let mut inline = self.inline.lock().unwrap_or_else(PoisonError::into_inner);
        let was = inline.is_some();
        match (inline.take(), wanted) {
            (Some(hook), true) => *inline = Some(hook),
            (None, false) => {}
            (None, true) => {
                let target = NonNull::new(target as *mut c_void).ok_or("no function")?;
                let detour = NonNull::new(self.detour as *mut c_void).ok_or("no detour")?;
                let hook = unsafe { Inline::attach_into(target, detour, &self.original) };
                *inline = Some(hook.map_err(|err| err.to_string())?);
            }
            (Some(hook), false) => {
                unsafe { hook.detach() }.map_err(|err| err.to_string())?;
            }
        }
        drop(inline);
        Ok(was != wanted)
    }
}

struct InEffect {
    elements: Arc<Elements>,
    mode: ThemeMode,
    generation: u64,
}

impl Deref for InEffect {
    type Target = Sheet;

    fn deref(&self) -> &Sheet {
        self.elements.get(self.mode)
    }
}

fn lays_out(sheet: &Sheet) -> bool {
    let ending = |target| sheet.index.any_ending_in(target);
    sheet.index.has_containers()
        || [Target::Node, Target::Svg, Target::Before, Target::After]
            .into_iter()
            .any(ending)
}

fn tint(under: [f32; 4], by: Color) -> [f32; 4] {
    let [hue, saturation, lightness, alpha] = color_to_hsla(by, None);
    [hue, saturation, lightness, under[3] * alpha]
}

fn sheet(wanted: impl FnOnce(&Sheet) -> bool) -> Option<Rc<InEffect>> {
    IN_EFFECT
        .try_with(|now| now.borrow().as_ref().filter(|sheet| wanted(sheet)).cloned())
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, PoisonError};

    use raven_themes::{Color, ThemeConfig, ThemeMode, ThemeSpec, save_config};

    use super::{Call, OFF, PUBLISHED, Published, apply, flush, guard, off, sheet};
    use crate::mana_theme::{
        self,
        tests::{TEST_LOCK, reset_for_test, shown},
    };

    #[test]
    fn a_recording_counts_each_path_most_often_first_up_to_its_limit_and_lights_one() {
        let clear = || {
            super::SEEN
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear()
        };
        clear();
        super::RECORDING.store(true, std::sync::atomic::Ordering::Release);
        let [chat, rail]: [&[&[u8]]; 2] = [&[b"app", b"chat"], &[b"app", b"rail"]];
        for path in [chat, rail, chat] {
            assert!(!super::seen(path));
        }
        let seen = super::recorded().elements;
        let ids = seen
            .iter()
            .map(|seen| (seen.id.as_str(), seen.path.join(" "), seen.count))
            .collect::<Vec<_>>();
        assert_eq!(
            ids,
            [
                ("chat", "app chat".to_owned(), 2),
                ("rail", "app rail".to_owned(), 1)
            ]
        );
        super::light(Some(vec!["app".to_owned(), "rail".to_owned()]));
        assert!(super::seen(rail) && !super::seen(chat) && !super::seen(&[b"rail"]));
        super::light(None);
        assert!(!super::seen(rail));
        for at in 0..super::MOST_SEEN {
            super::seen(&[format!("message-{at}").as_bytes()]);
        }
        assert_eq!(super::recorded().elements.len(), super::MOST_SEEN);
        super::RECORDING.store(false, std::sync::atomic::Ordering::Release);
        clear();
    }

    fn reset() {
        *OFF.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *PUBLISHED.lock().unwrap_or_else(PoisonError::into_inner) = Published {
            read: None,
            elements: None,
            fonts: Vec::new(),
            new: true,
        };
        flush(ThemeMode::Dark);
    }

    #[test]
    fn rules_take_effect_at_the_flush_in_discords_mode() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        reset();
        let css = "#a { gap: 1px; }\n.theme-light { #b { gap: 2px; } }";
        let elements = Arc::new(ThemeSpec::parse_css(css).elements());
        std::thread::scope(|scope| scope.spawn(|| apply(Some(&elements), "t", None)).join())
            .expect("apply");
        assert!(
            sheet(|_| true).is_none(),
            "nothing in effect before the flush"
        );
        for (mode, rules) in [(ThemeMode::Dark, 1), (ThemeMode::Light, 2)] {
            assert!(flush(mode), "{mode:?} redraws");
            assert_eq!(
                sheet(|_| true).map(|sheet| sheet.rules.len()),
                Some(rules),
                "{mode:?}"
            );
            assert!(!flush(mode), "{mode:?} again draws nothing");
        }
        apply(None, "t", None);
        assert!(flush(ThemeMode::Light));
        assert!(sheet(|_| true).is_none());
        assert!(
            !flush(ThemeMode::Dark),
            "a mode switch without rules draws nothing"
        );
        reset();
    }

    #[test]
    fn a_panic_unwinds_through_a_hook() {
        unsafe fn panics(_: Call) -> usize {
            panic!("in the hooked function");
        }
        let hook = hook!("panics", panics);
        let call = Call {
            x: [0; 8],
            d: [0.0; super::FLOATS],
        };
        let unwound = std::panic::catch_unwind(|| unsafe { call.invoke(hook.detour) });
        assert!(unwound.is_err());
    }

    #[test]
    fn failing_element_rules_leave_the_tokens_alone() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let home = std::env::temp_dir().join(format!("raven-off-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join("themes")).expect("themes folder");
        std::fs::write(
            home.join("themes/t.theme.css"),
            ":root { --radius-scale: 1.2; --background-base-low: #102030; }\n#nav { gap: 4px; }",
        )
        .expect("theme");
        let config = ThemeConfig {
            active: Some("t.theme.css".to_owned()),
            ..ThemeConfig::default()
        };
        save_config(&home.join("themes.json"), &config).expect("themes.json");
        let causes: [(&str, fn()); 2] = [
            ("a locator misses", || {
                off("element layout: no div layout".to_owned())
            }),
            ("a hook panics", || {
                guard("styling a container", || panic!("in a hook"))
            }),
        ];
        for (cause, fail) in causes {
            reset_for_test();
            reset();
            mana_theme::load_persisted(&home);
            flush(ThemeMode::Dark);
            assert!(
                sheet(|_| true).is_some_and(|sheet| sheet.rules.len() == 1),
                "{cause}"
            );
            fail();
            assert!(sheet(|_| true).is_none(), "{cause}: off at once");
            mana_theme::load_persisted(&home);
            flush(ThemeMode::Dark);
            assert!(sheet(|_| true).is_none(), "{cause}: element rules stay off");
            assert_eq!(mana_theme::radius_scale(), Some(1.2), "{cause}");
            assert_eq!(
                shown("background-base-low"),
                Some(Color::rgb(0x10, 0x20, 0x30)),
                "{cause}"
            );
        }
        reset_for_test();
        reset();
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_url_face_makes_its_name_the_family_in_its_file() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        reset();
        let home = std::env::temp_dir().join(format!("raven-font-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join("themes/fonts")).expect("fonts folder");
        std::fs::copy(
            "/System/Library/Fonts/Geneva.ttf",
            home.join("themes/fonts/g.ttf"),
        )
        .expect("a font file");
        let css = "@font-face { font-family: \"gg sans\"; src: url(\"fonts/g.ttf\"); }";
        let elements = Arc::new(ThemeSpec::parse_css(css).elements());
        apply(Some(&elements), "t", Some(&home));
        flush(ThemeMode::Dark);
        assert_eq!(crate::gpui_font::theme().0, "Geneva");
        reset();
        assert_eq!(crate::gpui_font::theme().0, "");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_local_face_needs_its_family_there() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        reset();
        let home =
            std::env::temp_dir().join(format!("raven-local-face-test-{}", std::process::id()));
        std::fs::create_dir_all(home.join("themes")).expect("themes folder");
        let css = "@font-face { font-family: \"Raven Missing\"; src: url(\"fonts/missing.ttf\"); }
                 @font-face { font-family: \"gg sans\"; src: local(\"raven missing\"); }
                 @font-face { font-family: \"gg sans mono\"; src: local(\"Menlo\"); }";
        let elements = Arc::new(ThemeSpec::parse_css(css).elements());
        apply(Some(&elements), "t", Some(&home));
        flush(ThemeMode::Dark);
        assert_eq!(crate::gpui_font::theme(), ("", "Menlo"));
        reset();
        let _ = std::fs::remove_dir_all(&home);
    }
}
