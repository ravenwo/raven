use std::{
    cell::{Cell, LazyCell},
    ptr,
    rc::Rc,
    sync::Once,
};

use raven_sigs::locate::{elements::NodeStyle, gpui_layout::StyleOffsets};
use raven_themes::elements::{
    Sheet,
    props::{Axis, Block, Edges, Flex, Len, Overflow, Placement, Prop, Sizes},
    rules::Rule,
    selector::{Level, NameSet, Target},
};

use crate::{
    elements::{
        Call, FOUND, Found, Hook, InEffect, guard, inspecting, lays_out,
        path::{self, DEEPEST, FRAMES, Frame, Stack},
        seen, sheet, tint,
    },
    gpui::{self, RawAnyElement, SharedString, Style},
    mana_theme::color_to_hsla,
};

pub static DIV: Hook = hook!("div layout", lay_out_div);
pub static NODE: Hook = hook!("layout request", request_layout);
pub static SVG: Hook = hook!("svg layout", lay_out_svg);

thread_local! {
   static WINDOW: Cell<usize> = const { Cell::new(0) };
   static ADDING: Cell<u32> = const { Cell::new(0) };
   static REM: Cell<f32> = const { Cell::new(16.0) };
}

const NO_ID: u8 = 0xFF;

pub fn at_zoom(px: f32) -> f32 {
    px * REM.try_with(Cell::get).unwrap_or(16.0) / 16.0
}

fn adding() -> bool {
    ADDING.try_with(Cell::get).is_ok_and(|count| count > 0)
}

unsafe fn request_layout(call: Call) -> usize {
    let rem = call.float(0, 2);
    if (4.0..=256.0).contains(&rem) {
        let _ = REM.try_with(|cell| cell.set(rem));
    }
    guard("styling a layout node", || unsafe {
        style_node(call.x[1], call.int(3, 2))
    });
    unsafe { NODE.pass(&call) }
}

unsafe fn lay_out_svg(call: Call) -> usize {
    guard("styling an svg", || unsafe {
        style_svg(call.x[0], call.x[3])
    });
    unsafe { SVG.pass(&call) }
}

unsafe fn leaf_rules(
    target: Target,
    window: usize,
) -> Option<(Rc<InEffect>, &'static Found, Stack<'static>)> {
    let sheet = sheet(|sheet| sheet.index.any_ending_in(target)).filter(|_| !adding())?;
    let found = FOUND.get()?;
    let stack = unsafe { found.stack(window) }?;
    Some((sheet, found, stack))
}

unsafe fn style_svg(window: usize, svg: usize) {
    let Some((sheet, found, stack)) =
        (unsafe { leaf_rules(Target::Svg, window) }).filter(|_| svg != 0)
    else {
        return;
    };
    let base = LazyCell::new(|| {
        let boxed = unsafe {
            (svg as *const u8)
                .add(found.svg.style_box)
                .cast::<*mut u8>()
                .read_unaligned()
        };
        unsafe { Boxed::open(boxed, found) }
    });
    leaf(&sheet, stack, Target::Svg, None, |rule| {
        if let Some(base) = &*base {
            write(&base.style, base.under, rule.props.iter());
        }
    });
}

fn leaf(
    sheet: &Sheet,
    stack: Stack<'_>,
    target: Target,
    count: Option<usize>,
    apply: impl FnMut(&Rule),
) {
    let _ = FRAMES.try_with(|frames| {
        let frames = frames.try_borrow().ok()?;
        let own = |parent: &Frame, count| {
            unsafe { crate::views::children(parent.div as *mut u8) }
                .is_none_or(|children| children.len() == count)
        };
        let parent = frames
            .last()
            .filter(|parent| count.is_none_or(|count| !own(parent, count)))?;
        let pushed = || stack.names(parent.id_len.min(stack.len()));
        let mut names = parent.names;
        pushed().for_each(|name| names.insert_name(name));
        let mut rules = sheet
            .index
            .ending_in(target)
            .map(|number| &sheet.rules[number as usize])
            .filter(|rule| names.contains(&rule.required))
            .peekable();
        rules.peek()?;
        let mut levels = [Level::EMPTY; DEEPEST];
        let mut count = path::read(&frames, stack, &mut levels)?;
        for (name, target) in pushed()
            .map(|name| (name, Target::Div))
            .chain([(&[][..], target)])
        {
            *levels.get_mut(count)? = Level {
                name,
                place: None,
                target,
                container: false,
            };
            count += 1;
        }
        rules
            .filter(|rule| rule.selector.matches(&levels[..count]))
            .for_each(apply);
        Some(())
    });
}

unsafe fn style_node(style: usize, count: usize) {
    let window = WINDOW.try_with(Cell::get).unwrap_or(0);
    let Some((sheet, found, stack)) =
        (unsafe { leaf_rules(Target::Node, window) }).filter(|_| style != 0)
    else {
        return;
    };
    leaf(&sheet, stack, Target::Node, Some(count), |rule| {
        unsafe { write_node(style as *mut u8, &found.nodes.style, &rule.props) };
    });
}

unsafe fn lay_out_div(call: Call) -> usize {
    let mut leave = Leave::default();
    guard("styling a container", || leave = unsafe { enter(&call) });
    let _leave = leave;
    unsafe { DIV.pass(&call) }
}

#[derive(Default)]
struct Leave {
    depth: Option<usize>,
    adding: bool,
}

impl Drop for Leave {
    fn drop(&mut self) {
        let Self { depth, adding } = *self;
        if depth.is_none() && !adding {
            return;
        }
        guard("leaving a container", || {
            if let Some(depth) = depth {
                let _ = FRAMES
                    .try_with(|frames| frames.try_borrow_mut().map(|mut f| f.truncate(depth)));
                if depth == 0 {
                    let _ = WINDOW.try_with(|cell| cell.set(0));
                }
            }
            if adding {
                let _ = ADDING.try_with(|cell| cell.set(cell.get().saturating_sub(1)));
            }
        });
    }
}

unsafe fn enter(call: &Call) -> Leave {
    let mut leave = Leave::default();
    let inspecting = inspecting();
    let styling = sheet(lays_out).is_some();
    if adding() || !(inspecting || styling) {
        return leave;
    }
    let [window, _, env, ..] = call.x;
    let div = if env == 0 {
        ptr::null_mut()
    } else {
        unsafe { *(env as *const *mut u8) }
    };
    let lit = inspecting && unsafe { inspect(window, div) };
    if styling {
        unsafe { lay_out(&mut leave, window, div) };
    }
    if lit && let Some(found) = FOUND.get() {
        unsafe { paint_over(found, div) };
    }
    leave
}

unsafe fn lay_out(leave: &mut Leave, window: usize, div: *mut u8) {
    leave.depth = FRAMES
        .try_with(|frames| {
            let mut frames = frames.try_borrow_mut().ok()?;
            let child = frames.last().and_then(|parent| {
                let children = unsafe { crate::views::children(parent.div as *mut u8) }?;
                let index = crate::views::holding(children, div)?;
                Some(place(index, children.len(), parent.added))
            });
            if child == Some(None) {
                leave.adding = ADDING.try_with(|cell| cell.set(cell.get() + 1)).is_ok();
                return None;
            }
            frames.push(Frame {
                place: child.flatten(),
                div: div.addr(),
                ..Frame::default()
            });
            Some(frames.len() - 1)
        })
        .ok()
        .flatten();
    let Some(depth) = leave.depth else {
        return;
    };
    if depth == 0 {
        let _ = WINDOW.try_with(|cell| cell.set(window));
    }
    if let Some(found) = FOUND.get()
        && !div.is_null()
    {
        unsafe { style(found, window, div, depth) };
    }
}

unsafe fn inspect(window: usize, div: *mut u8) -> bool {
    let Some(found) = FOUND.get() else {
        return false;
    };
    if div.is_null() {
        return false;
    }
    let has_id = unsafe {
        let interactivity = div
            .add(found.gpui.div.interactivity)
            .cast::<*mut u8>()
            .read_unaligned();
        !interactivity.is_null() && *interactivity.add(found.layout.element_id) != NO_ID
    };
    if !has_id {
        return false;
    }
    let Some(stack) = (unsafe { found.stack(window) }) else {
        return false;
    };
    if stack
        .len()
        .checked_sub(1)
        .and_then(|last| stack.name(last))
        .is_none()
    {
        return false;
    }
    let mut path = [&[][..]; DEEPEST];
    let mut len = 0;
    for name in stack.names(0) {
        let Some(slot) = path.get_mut(len) else {
            return false;
        };
        *slot = name;
        len += 1;
    }
    seen(&path[..len])
}

const PAINT_OVER: [Prop; 6] = {
    let red = raven_themes::Color {
        r: 0xff,
        g: 0x40,
        b: 0x40,
        a: 0xff,
    };
    let width = Len::Dpx(2.0);
    [
        Prop::Background(raven_themes::Color { a: 0x40, ..red }),
        Prop::BorderColor(red),
        Prop::Edge(Edges::BorderWidth, 0, width),
        Prop::Edge(Edges::BorderWidth, 1, width),
        Prop::Edge(Edges::BorderWidth, 2, width),
        Prop::Edge(Edges::BorderWidth, 3, width),
    ]
};

unsafe fn paint_over(found: &Found, div: *mut u8) {
    let boxed = unsafe {
        let interactivity = div
            .add(found.gpui.div.interactivity)
            .cast::<*mut u8>()
            .read_unaligned();
        if interactivity.is_null() {
            return;
        }
        Boxed::open(
            interactivity
                .add(found.styles.style)
                .cast::<*mut u8>()
                .read_unaligned(),
            found,
        )
    };
    if let Some(boxed) = boxed {
        write(&boxed.style, boxed.under, PAINT_OVER.iter());
    }
}

fn place(index: usize, count: usize, [before, after]: [bool; 2]) -> Option<(u32, u32)> {
    let ours = (before && index == 0) || (after && index + 1 == count);
    let total = count.saturating_sub(usize::from(before) + usize::from(after));
    let number = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    (!ours).then(|| (number(index + 1 - usize::from(before)), number(total)))
}

unsafe fn style(found: &Found, window: usize, div: *mut u8, depth: usize) {
    let (interactivity, base, has_id) = unsafe {
        let interactivity = div
            .add(found.gpui.div.interactivity)
            .cast::<*mut u8>()
            .read_unaligned();
        if interactivity.is_null() {
            return;
        }
        let base = interactivity
            .add(found.styles.style)
            .cast::<*mut u8>()
            .read_unaligned();
        (
            interactivity,
            base,
            *interactivity.add(found.layout.element_id) != NO_ID,
        )
    };
    let Some(stack) = (unsafe { found.stack(window) }) else {
        return;
    };
    let base = LazyCell::new(|| unsafe { Boxed::open(base, found) });
    let mut hover = None;
    let styled = container(stack, depth, has_id, |rule| {
        let boxed = match rule.block {
            Block::Set => base.as_ref(),
            Block::Hover if has_id => {
                if hover.is_none() {
                    hover = unsafe { hover_box(found, interactivity, &rule.props) };
                }
                hover.as_ref()
            }
            Block::Hover => None,
        };
        if let Some(boxed) = boxed {
            write(&boxed.style, boxed.under, rule.props.iter());
        }
    });
    let Some((sheet, since)) = styled else {
        return;
    };
    let [before, after] =
        [Target::Before, Target::After].map(|ending| added(&sheet, stack, since, ending));
    let added = [before.is_some(), after.is_some()];
    if added == [false; 2] {
        return;
    }
    let (before, after) = (before.into_iter().collect(), after.into_iter().collect());
    unsafe { crate::views::fill(div, before, after, false) };
    let _ = FRAMES.try_with(|frames| {
        if let Ok(mut frames) = frames.try_borrow_mut()
            && let Some(frame) = frames.get_mut(depth)
        {
            frame.added = added;
        }
    });
}

fn container(
    stack: Stack<'_>,
    depth: usize,
    has_id: bool,
    apply: impl FnMut(&Rule),
) -> Option<(Rc<InEffect>, usize)> {
    let sheet = sheet(lays_out)?;
    let len = stack.len();
    let own = has_id
        .then(|| len.checked_sub(1).and_then(|last| stack.name(last)))
        .flatten();
    let (names, since) = FRAMES
        .try_with(|frames| {
            let mut frames = frames.try_borrow_mut().ok()?;
            let parent = depth
                .checked_sub(1)
                .and_then(|parent| frames.get(parent))
                .copied();
            let mut names = parent.map_or_default(|parent| parent.names);
            let since = parent.map_or(0, |parent| parent.id_len.min(len));
            for name in stack.names(since) {
                names.insert_name(name);
            }
            let frame = frames.get_mut(depth)?;
            frame.id_len = len;
            frame.named = own.is_some();
            frame.names = names;
            Some((names, since))
        })
        .ok()
        .flatten()?;
    apply_matching(&sheet, own.unwrap_or_default(), names, stack, depth, apply);
    Some((sheet, since))
}

fn apply_matching(
    sheet: &Sheet,
    own: &[u8],
    names: NameSet,
    stack: Stack<'_>,
    depth: usize,
    apply: impl FnMut(&Rule),
) {
    let mut rules = sheet
        .index
        .candidates(own)
        .map(|number| &sheet.rules[number as usize])
        .filter(|rule| names.contains(&rule.required))
        .peekable();
    if rules.peek().is_none() {
        return;
    }
    let mut levels = [Level::EMPTY; DEEPEST];
    let read = FRAMES
        .try_with(|frames| path::read(&frames.try_borrow().ok()?[..=depth], stack, &mut levels));
    if let Ok(Some(count)) = read {
        rules
            .filter(|rule| rule.selector.matches(&levels[..count]))
            .for_each(apply);
    }
}

fn added(sheet: &Sheet, stack: Stack<'_>, since: usize, ending: Target) -> Option<RawAnyElement> {
    let len = stack.len();
    if len <= since || stack.name(len - 1).is_none() || !sheet.index.any_ending_in(ending) {
        return None;
    }
    let names = || stack.names(0).take(DEEPEST - 1);
    let mut present = NameSet::default();
    names().for_each(|name| present.insert_name(name));
    let mut rules = sheet
        .index
        .ending_in(ending)
        .map(|number| &sheet.rules[number as usize])
        .filter(|rule| present.contains(&rule.required))
        .peekable();
    rules.peek()?;
    let level = |name, target| Level {
        name,
        target,
        container: false,
        ..Level::EMPTY
    };
    let path = names()
        .map(|name| level(name, Target::Div))
        .chain([level(&[][..], Target::Box)])
        .collect::<Vec<_>>();
    let props = rules
        .filter(|rule| rule.selector.matches(&path))
        .flat_map(|rule| rule.props.iter())
        .collect::<Vec<_>>();
    let content = props.iter().rev().find_map(|prop| match prop {
        Prop::Content(text) => Some(text),
        _ => None,
    })?;
    let mut div = gpui::raw_div()?;
    gpui::style_div(&mut div, |style| write(style, None, props.iter().copied()));
    if !content.is_empty() {
        let mut text = gpui::str_to_any(content)?;
        gpui::push_any(&mut div, &mut text);
    }
    gpui::div_any(div)
}

struct Boxed {
    style: Style,
    under: Option<[f32; 4]>,
}

impl Boxed {
    unsafe fn open(ptr: *mut u8, found: &Found) -> Option<Self> {
        is_style_box(ptr, found).then(|| Self::new(unsafe { Style::at(ptr, &found.gpui.style) }))
    }

    fn new(style: Style) -> Self {
        Self {
            under: style.solid(),
            style,
        }
    }
}

#[expect(
    clippy::cast_ptr_alignment,
    reason = "the slot uses unaligned reads and writes"
)]
unsafe fn hover_box(found: &Found, interactivity: *mut u8, props: &[Prop]) -> Option<Boxed> {
    let at = &found.gpui.style;
    unsafe {
        let slot = interactivity.add(found.styles.hover).cast::<*mut u8>();
        let boxed = slot.read_unaligned();
        if !boxed.is_null() {
            return Boxed::open(boxed, found);
        }
        if props
            .iter()
            .all(|prop| matches!(prop, Prop::BackgroundTint(_)))
        {
            return None;
        }
        let unset = gpui::unset_refinement()?;
        let fresh = gpui::host_alloc(at.bytes, 8)?;
        std::ptr::copy_nonoverlapping(unset.as_ptr(), fresh, unset.len().min(at.bytes));
        slot.write_unaligned(fresh);
        Some(Boxed::new(Style::at(fresh, at)))
    }
}

struct Boxes {
    padding: [usize; 4],
    margin: [usize; 4],
    inset: [usize; 4],
    border: Option<[usize; 4]>,
    radius: Option<[usize; 4]>,
    gap: [usize; 2],
    sizes: [[usize; 2]; 3],
    position: usize,
    display: usize,
}

impl From<&StyleOffsets> for Boxes {
    fn from(at: &StyleOffsets) -> Self {
        Self {
            padding: at.padding,
            margin: at.margin,
            inset: at.inset,
            border: Some(at.border_widths),
            radius: Some(at.corner_radii),
            gap: at.gap,
            sizes: [at.size, at.min_size, at.max_size],
            position: at.position,
            display: at.display,
        }
    }
}

impl From<&NodeStyle> for Boxes {
    fn from(at: &NodeStyle) -> Self {
        Self {
            padding: at.padding,
            margin: at.margin,
            inset: at.inset,
            border: None,
            radius: None,
            gap: at.gap,
            sizes: [at.size, at.min_size, at.max_size],
            position: at.position,
            display: at.display,
        }
    }
}

fn write_box(
    at: &Boxes,
    prop: &Prop,
    mut word: impl FnMut(usize, u64),
    byte: impl FnOnce(usize, u8),
) -> bool {
    match prop {
        Prop::Edge(edges, side, len) => {
            let (fields, encoded) = match edges {
                Edges::Padding => (Some(at.padding), definite_word(*len)),
                Edges::Margin => (Some(at.margin), Some(length_word(*len))),
                Edges::Inset => (Some(at.inset), Some(length_word(*len))),
                Edges::BorderWidth => (at.border, absolute_word(*len)),
                Edges::Radius => (at.radius, absolute_word(*len)),
            };
            if let (Some(fields), Some(encoded)) = (fields, encoded)
                && let Some(&field) = fields.get(usize::from(*side))
            {
                word(field, encoded);
            }
        }
        Prop::Gap(len) => {
            if let Some(encoded) = definite_word(*len) {
                at.gap.iter().for_each(|&field| word(field, encoded));
            }
        }
        Prop::AxisGap(axis, len) => {
            if let Some(encoded) = definite_word(*len) {
                word(at.gap[usize::from(*axis == Axis::Height)], encoded);
            }
        }
        Prop::Size(sizes, axis, len) => {
            let fields = match sizes {
                Sizes::Size => at.sizes[0],
                Sizes::Min => at.sizes[1],
                Sizes::Max => at.sizes[2],
            };
            word(
                fields[usize::from(*axis == Axis::Height)],
                length_word(*len),
            );
        }
        Prop::Position(placement) => byte(at.position, u8::from(*placement == Placement::Absolute)),
        Prop::Hidden => byte(at.display, gpui::DISPLAY_NONE),
        _ => return false,
    }
    true
}

fn write<'a>(style: &Style, under: Option<[f32; 4]>, props: impl IntoIterator<Item = &'a Prop>) {
    let at = style.at;
    let boxes = Boxes::from(at);
    for prop in props {
        if write_box(
            &boxes,
            prop,
            |field, word| style.length(field, word),
            |field, byte| {
                style.set(field, byte);
            },
        ) {
            continue;
        }
        match prop {
            Prop::Background(color) => style.solid_background(color_to_hsla(*color, None)),
            Prop::BackgroundTint(color) => {
                if let Some(under) = under {
                    style.solid_background(tint(under, *color));
                }
            }
            Prop::TextColor(color) => style.hsla(at.text_color, color_to_hsla(*color, None)),
            Prop::BorderColor(color) => style.hsla(at.border_color, color_to_hsla(*color, None)),
            Prop::Opacity(opacity) => style.float(at.opacity, *opacity),
            Prop::Flex(flex, keyword) => {
                let field = match flex {
                    Flex::Direction => at.flex_direction,
                    Flex::AlignItems => at.align_items,
                    Flex::AlignSelf => at.align_self,
                    Flex::JustifyContent => at.justify_content,
                    Flex::Wrap => at.flex_wrap,
                };
                style.set(field, *keyword);
            }
            Prop::FlexGrow(grow) => {
                if let Some(field) = at.flex_grow {
                    style.float(field, *grow);
                }
            }
            Prop::FlexShrink(shrink) => style.float(at.flex_shrink, *shrink),
            Prop::Overflow(overflow) => {
                style.set(at.overflow_x, overflow_byte(*overflow));
                style.set(at.overflow_y, overflow_byte(*overflow));
            }
            Prop::AxisOverflow(axis, overflow) => {
                let field = match axis {
                    Axis::Width => at.overflow_x,
                    Axis::Height => at.overflow_y,
                };
                style.set(field, overflow_byte(*overflow));
            }
            Prop::FontFamily(family) => {
                let family = SharedString::from_static(gpui::intern_str(family));
                style.shared_string(at.font_family, family);
            }
            Prop::FontSize(len) => {
                if let Some(word) = absolute_word(*len) {
                    style.length(at.font_size, word);
                }
            }
            Prop::LineHeight(len) => {
                if let Some(word) = definite_word(*len) {
                    style.length(at.line_height, word);
                }
            }
            Prop::FontWeight(weight) => {
                if let Some(field) = at.font_weight {
                    style.float(field, *weight);
                }
            }
            _ => {}
        }
    }
}

const fn overflow_byte(overflow: Overflow) -> u8 {
    match overflow {
        Overflow::Visible => 0,
        Overflow::Clip => 1,
        Overflow::Hidden => 2,
    }
}

unsafe fn write_node(style: *mut u8, at: &NodeStyle, props: &[Prop]) {
    let boxes = Boxes::from(at);
    for prop in props {
        write_box(
            &boxes,
            prop,
            |field, word| unsafe { style.add(field).cast::<u64>().write_unaligned(word) },
            |field, byte| unsafe { style.add(field).write(byte) },
        );
    }
}

fn length_word(len: Len) -> u64 {
    match len {
        Len::Px(px) => gpui::zoomed(px),
        Len::Dpx(px) => gpui::gpui_px(px),
        Len::Fraction(part) => gpui::fraction(part),
        Len::Auto => gpui::LENGTH_AUTO,
    }
}

fn definite_word(len: Len) -> Option<u64> {
    (len != Len::Auto).then(|| length_word(len))
}

fn absolute_word(len: Len) -> Option<u64> {
    matches!(len, Len::Px(_) | Len::Dpx(_)).then(|| length_word(len))
}

fn is_style_box(ptr: *const u8, found: &Found) -> bool {
    let boxed =
        !ptr.is_null() && ptr.addr().is_multiple_of(16) && is_block_of(ptr, found.gpui.style.bytes);
    if !boxed && !ptr.is_null() {
        static TOLD: Once = Once::new();
        TOLD.call_once(|| {
            log::warn!(
                "element rules: the system allocator knows no style box at {ptr:p}, so rules that \
             write to one like it do nothing (under a preloaded allocator, all of them)"
            );
        });
    }
    boxed
}

#[cfg(target_os = "macos")]
fn is_block_of(ptr: *const u8, bytes: usize) -> bool {
    unsafe { libc::malloc_size(ptr.cast()) == libc::malloc_good_size(bytes) }
}

#[cfg(target_os = "linux")]
fn is_block_of(ptr: *const u8, bytes: usize) -> bool {
    use crate::os::DesktopOs;
    const FLAGS: usize = 0b111;
    const MMAPPED: usize = 0b010;
    const MIN: usize = 32;
    let word = size_of::<usize>();
    let header = crate::os::Os::read_memory(ptr.addr().wrapping_sub(word), word)
        .and_then(|bytes| Some(usize::from_ne_bytes(bytes.try_into().ok()?)));
    let fits = (bytes + word).next_multiple_of(16).max(MIN);
    header.is_some_and(|header| {
        header & MMAPPED == 0 && (fits..fits + MIN).contains(&(header & !FLAGS))
    })
}

#[cfg(windows)]
fn is_block_of(ptr: *const u8, bytes: usize) -> bool {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcessHeap() -> *mut c_void;
        fn HeapValidate(heap: *mut c_void, flags: u32, block: *const c_void) -> i32;
        fn HeapSize(heap: *mut c_void, flags: u32, block: *const c_void) -> usize;
    }
    unsafe {
        let heap = GetProcessHeap();
        HeapValidate(heap, 0, ptr.cast()) != 0 && HeapSize(heap, 0, ptr.cast()) == bytes
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
const fn is_block_of(_: *const u8, _: usize) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::{rc::Rc, sync::Arc};

    use raven_sigs::locate::gpui_layout::StyleOffsets;
    use raven_themes::{Color, ThemeMode, ThemeSpec, elements::selector::NameSet};

    use super::*;
    use crate::elements::{
        IN_EFFECT, InEffect,
        paint::HOOKS,
        path::tests::{READS, stack},
    };

    #[cfg(target_os = "macos")]
    #[test]
    fn a_style_box_is_known_by_the_size_it_was_asked_for() {
        for bytes in [0x280, 0x288, 0x3F0, 0x4D0] {
            unsafe {
                let block = libc::malloc(bytes).cast::<u8>();
                assert!(is_block_of(block, bytes), "{bytes:#x}");
                assert!(!is_block_of(block, bytes / 2), "{bytes:#x}");
                assert!(!is_block_of(block.add(16), bytes), "{bytes:#x}");
                libc::free(block.cast());
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_a_heap_block_of_the_size_is_a_style_box() {
        const BYTES: usize = 0x280;
        unsafe {
            let block = libc::malloc(BYTES).cast::<u8>();
            assert!(is_block_of(block, BYTES));
            assert!(!is_block_of(block, BYTES / 2));
            libc::free(block.cast());
            assert!(!is_block_of(0x10 as *const u8, BYTES));
            let page = 4096;
            let pages = libc::mmap(
                std::ptr::null_mut(),
                2 * page,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            assert_ne!(pages, libc::MAP_FAILED);
            libc::munmap(pages, page);
            assert!(!is_block_of(pages.cast::<u8>().add(page), BYTES));
            libc::munmap(pages.cast::<u8>().add(page).cast(), page);
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_a_process_heap_block_of_the_size_is_a_style_box() {
        const BYTES: usize = 0x280;
        let layout = std::alloc::Layout::from_size_align(BYTES, 8).expect("a layout");
        unsafe {
            let block = std::alloc::alloc(layout);
            assert!(is_block_of(block, BYTES));
            assert!(!is_block_of(block, BYTES / 2));
            assert!(!is_block_of(block.add(16), BYTES));
            std::alloc::dealloc(block, layout);
        }
        assert!(!is_block_of(0x10 as *const u8, BYTES));
    }

    fn offsets() -> &'static StyleOffsets {
        const ELSEWHERE: usize = 0xF8;
        Box::leak(Box::new(StyleOffsets {
            bytes: 0x100,
            background: 0,
            font_family: 0x48,
            font_weight: Some(0x60),
            font_size: 0x68,
            line_height: 0x70,
            align_items: 0x78,
            text_color: ELSEWHERE,
            white_space: ELSEWHERE,
            font_style: None,
            underline: None,
            strikethrough: None,
            flex_shrink: ELSEWHERE,
            flex_grow: None,
            opacity: ELSEWHERE,
            border_color: ELSEWHERE,
            overflow_x: ELSEWHERE,
            restrict_scroll: None,
            overflow_y: ELSEWHERE,
            position: ELSEWHERE,
            flex_wrap: ELSEWHERE,
            display: ELSEWHERE,
            flex_direction: ELSEWHERE,
            align_self: ELSEWHERE,
            justify_content: ELSEWHERE,
            mouse_cursor: ELSEWHERE,
            border_widths: [ELSEWHERE; 4],
            corner_radii: [ELSEWHERE; 4],
            padding: [ELSEWHERE; 4],
            margin: [ELSEWHERE; 4],
            inset: [ELSEWHERE; 4],
            gap: [ELSEWHERE; 2],
            size: [0x80, 0x88],
            min_size: [ELSEWHERE; 2],
            max_size: [ELSEWHERE; 2],
        }))
    }

    #[test]
    fn a_container_rule_tints_only_a_solid_background() {
        let at = offsets();
        let mut bytes = [0_u8; 0x100];
        bytes[4] = 2;
        let style = unsafe { Style::at(bytes.as_mut_ptr(), at) };
        let red = Prop::BackgroundTint(Color::rgba(255, 0, 0, 128));
        let boxed = Boxed::new(style);
        write(&boxed.style, boxed.under, [&red]);
        let style = boxed.style;
        assert_eq!(style.solid(), None, "unset stays unset");
        style.solid_background([0.5, 0.5, 0.5, 0.5]);
        let boxed = Boxed::new(style);
        let center = Prop::Flex(Flex::AlignItems, 4);
        write(&boxed.style, boxed.under, &[red, center]);
        let blue = Color::rgba(0, 0, 255, 64);
        write(&boxed.style, boxed.under, &[Prop::BackgroundTint(blue)]);
        let [hue, saturation, lightness, alpha] = color_to_hsla(blue, None);
        assert_eq!(
            boxed.style.solid(),
            Some([hue, saturation, lightness, 0.5 * alpha])
        );
        assert_eq!(bytes[0x78], 4);
    }

    #[test]
    fn a_hook_with_no_rules_passes_every_register_on() {
        thread_local! {
           static CALLS: Cell<Vec<Call>> = const { Cell::new(Vec::new()) };
        }
        unsafe fn note(call: Call) -> usize {
            let mut calls = CALLS.take();
            calls.push(call);
            CALLS.set(calls);
            7
        }
        let original = hook!("original", note).detour as *mut std::ffi::c_void;
        let passed = Call {
            x: [1, 2, 3, 4, 5, 6, 7, 8],
            d: std::array::from_fn(|at| f64::from(9 + u8::try_from(at).unwrap_or(0))),
        };
        FRAMES.set(vec![Frame::default()]);
        for hook in [&DIV, &NODE, &SVG].into_iter().chain(&HOOKS) {
            hook.original
                .store(original, std::sync::atomic::Ordering::Release);
            let answer = unsafe { passed.invoke(hook.detour) };
            assert_eq!((answer, CALLS.take()), (7, vec![passed]), "{}", hook.what);
            assert_eq!(FRAMES.with_borrow(Vec::len), 1, "{}", hook.what);
        }
        FRAMES.take();
    }

    #[test]
    fn a_node_is_below_every_div_though_no_rule_styles_one() {
        let css = "#list > node { gap: 1px; }\n#list > div > node { gap: 2px; }";
        let elements = Arc::new(ThemeSpec::parse_css(css).elements());
        IN_EFFECT.set(Some(Rc::new(InEffect {
            elements,
            mode: ThemeMode::Dark,
            generation: 1,
        })));
        let bytes = stack(&[Some("list")]);
        let stack = Stack::new(&bytes);
        let frame = Frame::default();
        FRAMES.set(vec![frame; 2]);
        container(stack, 0, true, |_| {});
        container(stack, 1, false, |_| {});
        let sheet = IN_EFFECT.take().expect("sheet");
        let mut applied = Vec::new();
        leaf(&sheet, stack, Target::Node, None, |rule| {
            applied.extend(rule.props.iter().cloned())
        });
        FRAMES.take();
        assert_eq!(applied, [Prop::Gap(Len::Px(2.0))]);
    }

    #[test]
    fn a_leafs_path_waits_for_a_rule_whose_names_match() {
        let css = "#list > node { gap: 1px; }";
        let sheet = ThemeSpec::parse_css(css).elements().dark;
        let applied = |name| {
            let bytes = stack(&[Some(name)]);
            let stack = Stack::new(&bytes);
            let mut names = NameSet::default();
            stack.names(0).for_each(|name| names.insert_name(name));
            let frame = Frame {
                id_len: 1,
                named: true,
                names,
                ..Frame::default()
            };
            FRAMES.set(vec![frame]);
            READS.set(0);
            let mut applied = 0;
            leaf(&sheet, stack, Target::Node, None, |_| applied += 1);
            FRAMES.take();
            (READS.get(), applied)
        };
        assert_eq!(applied("other"), (0, 0));
        assert_eq!(applied("list"), (1, 1));
    }

    #[test]
    fn a_node_rule_writes_only_what_a_style_holds() {
        let at = NodeStyle {
            display: 0,
            position: 1,
            padding: [8, 16, 24, 32],
            margin: [40, 48, 56, 64],
            inset: [72, 80, 88, 96],
            gap: [104, 112],
            size: [120, 128],
            min_size: [136, 144],
            max_size: [152, 160],
        };
        let mut style = [0xAA_u8; 168];
        let unwritten = [
            Prop::Gap(Len::Auto),
            Prop::Edge(Edges::Padding, 0, Len::Auto),
            Prop::Opacity(0.5),
            Prop::Edge(Edges::Radius, 0, Len::Px(4.0)),
        ];
        unsafe {
            write_node(style.as_mut_ptr(), &at, &unwritten);
            assert_eq!(style, [0xAA; 168]);
            write_node(style.as_mut_ptr(), &at, &[Prop::Gap(Len::Px(4.0))]);
        }
        assert_eq!(
            style[104..112],
            gpui::zoomed(4.0).to_ne_bytes(),
            "px in rems"
        );
    }

    #[test]
    fn an_added_child_takes_no_place() {
        let places = |added| {
            (0..4)
                .map(|index| place(index, 4, added))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            places([false; 2]),
            [Some((1, 4)), Some((2, 4)), Some((3, 4)), Some((4, 4))]
        );
        assert_eq!(
            places([true, false]),
            [None, Some((1, 3)), Some((2, 3)), Some((3, 3))]
        );
        assert_eq!(
            places([true, true]),
            [None, Some((1, 2)), Some((2, 2)), None]
        );
    }
}
