use std::collections::{BTreeMap, HashMap};

use crate::{
    Found,
    index::{
        Func, Index, Isa, Op, Reg, Step, Value,
        flow::{self, Val},
    },
    locate::{
        abi::{Abi, Arg},
        channel, gpui, gpui_layout,
        hosted::radio::IdLayout,
        scale_fade,
    },
};

fn copy_regs(isa: Isa) -> Option<[(Reg, Reg); 2]> {
    const RDI: Reg = 7;
    const RCX: Reg = 1;
    let memcpy = (isa.arg(0)?, isa.arg(2)?);
    match isa {
        Isa::X86_64 { .. } => Some([(RDI, RCX), memcpy]),
        _ => Some([memcpy; 2]),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Clickable {
    pub new: usize,
    pub id: IdArg,
    pub into_any: usize,
    pub size: usize,
    pub inner: usize,
    pub inner_size: usize,
    pub tooltip: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum IdArg {
    Str,
    Element(IdLayout),
}

const TYPE_NAME: &[u8] = b"mana_gpui::components::clickable::Clickable";

const INTO_ANY: Abi = Abi::sret(&[Arg::Ptr]);

pub fn clickable(ix: &Index<'_>) -> Found<Clickable> {
    let into_any = ix
        .literal(TYPE_NAME)
        .iter()
        .max_by_key(|func| func.callers().iter().count())
        .map(|func| func.start)
        .ok_or("Clickable is never named in code")?;
    let (new, size, tooltip) = toolbar_placement(ix).or_else(|err| {
        let into_any = ix.func(into_any)?;
        element_placement(ix, &into_any, false)
            .or_else(|plain| {
                element_placement(ix, &into_any, true).map_err(|simd| format!("{plain}; {simd}"))
            })
            .map_err(|later| format!("{err}, and {later}"))
    })?;
    let new_func = ix.func(new)?;
    let (inner, inner_size) = inner_block(ix, &new_func)
        .ok_or_else(|| format!("Clickable::new {new:#x} copies no inner Div"))?;
    let id = id_arg(ix, &new_func)?;
    let args: &[Arg] = match id {
        IdArg::Str => &[Arg::Ptr, Arg::Scalar, Arg::Ptr],
        IdArg::Element(_) => &[Arg::Ptr, Arg::Ptr],
    };
    Abi::sret(args).check(ix, "Clickable::new", new)?;
    INTO_ANY.check(ix, "Clickable::into_any", into_any)?;
    Ok(Clickable {
        new,
        id,
        into_any,
        size,
        inner,
        inner_size,
        tooltip,
    })
}

fn id_arg(ix: &Index<'_>, new: &Func<'_>) -> Found<IdArg> {
    let first = usize::from(ix.isa.arg(0) == Some(ix.isa.sret()));
    let steps = new.flat_steps();
    let read = |index: usize| -> Option<bool> {
        let arg = ix.isa.arg(index)?;
        for step in &steps {
            match step.op {
                Op::Load { base, .. }
                | Op::LoadPair { base, .. }
                | Op::VecLoad { base, .. }
                | Op::VecLoadPair { base, .. }
                    if base == arg =>
                {
                    return Some(true);
                }
                Op::Move { src, .. } if src == arg => return Some(false),
                Op::Offset { base, .. } if base == arg => return Some(false),
                Op::Store { value, base, .. } if base == arg || value == Value::Reg(arg) => {
                    return Some(false);
                }
                Op::StorePair { values, base, .. } if base == arg || values.contains(&arg) => {
                    return Some(false);
                }
                Op::Call(_) => return None,
                _ => {}
            }
            if step.writes & 1 << arg != 0 {
                return None;
            }
        }
        None
    };
    match (read(first), read(first + 1), read(first + 2)) {
        (Some(false), Some(_), Some(_)) => Ok(IdArg::Str),
        (Some(true), Some(_), None) => {
            let fade = scale_fade::scale_fade(ix)?.layout;
            Ok(IdArg::Element(IdLayout {
                tag_at: fade.element_id_tag_off,
                tag: fade.element_id_tag,
                key: fade.element_id_key,
                name: fade.element_id_str,
            }))
        }
        reads => Err(format!(
            "Clickable::new {:#x} reads its arguments as {reads:?}, neither an id string nor an \
             ElementId",
            new.start
        )),
    }
}

fn toolbar_placement(ix: &Index<'_>) -> Found<(usize, usize, usize)> {
    let toolbar = channel::channel_toolbar(ix)?;
    let builder = ix.func(toolbar.button)?;
    let mut works = vec![builder];
    works.extend(
        builder
            .calls()
            .into_iter()
            .filter_map(|callee| ix.function(callee)),
    );
    let found = works
        .iter()
        .filter_map(|func| {
            placement(ix.isa, func, false)
                .and_then(|(calls, field, _)| Some((*calls.first()?, field)))
        })
        .collect::<Vec<_>>();
    let (new, tooltip) = match found.as_slice() {
        [found] => *found,
        found => return Err(format!("toolbar button tooltip placements: {found:x?}")),
    };
    if tooltip >= toolbar.button_size {
        return Err(format!(
            "the tooltip placement +{tooltip:#x} sits past the {:#x}-byte Clickable",
            toolbar.button_size
        ));
    }
    Ok((new, toolbar.button_size, tooltip))
}

fn element_placement(
    ix: &Index<'_>,
    into_any: &Func<'_>,
    simd: bool,
) -> Found<(usize, usize, usize)> {
    let div = gpui_layout::gpui_layouts(ix, &gpui::gpui(ix)?)?.div.size;
    let mut built = BTreeMap::<usize, usize>::new();
    for caller in into_any.callers() {
        let mut calls = caller.calls();
        calls.sort_unstable();
        calls.dedup();
        for callee in calls {
            *built.entry(callee).or_default() += 1;
        }
    }
    let inner = |func: &Func<'_>| {
        if simd {
            inner_block(ix, func)
        } else {
            inner_copy(ix, func)
        }
    };
    let mut candidates = built
        .into_iter()
        .filter_map(|(callee, count)| Some((ix.function(callee)?, count)))
        .filter(|(func, _)| {
            inner(func).is_some_and(|(inner, size)| {
                size == div
                    && unset_bytes(ix, func, simd)
                        .iter()
                        .any(|&byte| byte >= inner + size)
            })
        })
        .collect::<Vec<_>>();
    candidates.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    let mut first = None;
    let mut found = None;
    for (new, _) in &candidates {
        match tooltip_of(ix, new, simd).and_then(|tooltip| Ok((tooltip, id_arg(ix, new)?))) {
            Ok((tooltip, _)) => {
                found = Some((new.start, tooltip));
                break;
            }
            Err(err) => {
                first.get_or_insert(err);
            }
        }
    }
    let (new, tooltip) = found.ok_or_else(|| {
        first.unwrap_or_else(|| "no caller of Clickable::into_any builds one".to_owned())
    })?;
    let length = ix.isa.arg(2).ok_or("no third argument register")?;
    let copied = |steps: &[Step]| {
        steps.iter().enumerate().find_map(|(at, step)| {
            let Op::Imm { reg, value } = step.op else {
                return None;
            };
            let call = steps[at + 1..].iter().take(3).position(flow::calls)?;
            (reg == length
                && !steps[at + 1..=at + call]
                    .iter()
                    .any(|step| matches!(step.op, Op::Imm { reg, .. } if reg == length)))
            .then(|| usize::try_from(value).ok())?
        })
    };
    let size = copied(&into_any.flat_steps())
        .or_else(|| copied(&into_any.steps()))
        .ok_or_else(|| format!("Clickable::into_any {:#x} copies no value", into_any.start))?;
    if tooltip >= size {
        return Err(format!(
            "the tooltip placement +{tooltip:#x} sits past the {size:#x}-byte Clickable"
        ));
    }
    Ok((new, size, tooltip))
}

fn tooltip_of(ix: &Index<'_>, new: &Func<'_>, simd: bool) -> Found<usize> {
    let unset = unset_bytes(ix, new, simd);
    let mut placements = BTreeMap::<usize, bool>::new();
    let stubs = new
        .callers()
        .iter()
        .filter(|caller| {
            ix.outlined(caller.start, 12)
                .is_some_and(|steps| steps.last().map(|step| step.op) == Some(Op::Jump(new.start)))
        })
        .map(|stub| stub.start)
        .collect::<Vec<_>>();
    for caller in new.flat_callers().iter() {
        if let Some((_, tooltip, value)) =
            placement(ix.isa, caller, simd).filter(|(calls, tooltip, _)| {
                calls
                    .iter()
                    .any(|called| *called == new.start || stubs.contains(called))
                    && unset.contains(tooltip)
            })
        {
            *placements.entry(tooltip).or_default() |= matches!(value, Value::Imm(_));
        }
    }
    let targets = [&[new.start][..], &stubs].concat();
    for caller in new.flat_callers().iter() {
        for field in stored_after(ix.isa, caller, &targets, &unset) {
            placements.insert(field, true);
        }
    }
    if placements.is_empty() {
        placements = setter_placements(ix, new, &unset);
    }
    let constant = placements
        .iter()
        .filter_map(|(&tooltip, &constant)| constant.then_some(tooltip))
        .collect::<Vec<_>>();
    match (
        placements.keys().collect::<Vec<_>>().as_slice(),
        constant.as_slice(),
    ) {
        (_, [tooltip]) => Ok(*tooltip),
        ([flag], []) if unset.contains(&(**flag + 1)) => Ok(**flag + 1),
        ([tooltip], _) => Ok(**tooltip),
        _ => Err(format!(
            "Clickable::new {:#x} callers' tooltip placements: {placements:x?}",
            new.start
        )),
    }
}

fn stored_after(isa: Isa, func: &Func<'_>, targets: &[usize], unset: &[usize]) -> Vec<usize> {
    const REACH: usize = 4;
    let steps = func.steps();
    let mut fields = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        if !matches!(step.op, Op::Call(callee) if targets.contains(&callee)) {
            continue;
        }
        fields.extend(steps[at + 1..].iter().take(REACH).filter_map(|step| {
            match step.op {
                Op::Store {
                    value,
                    offset,
                    size: 1,
                    ..
                } if matches!(value, Value::Imm(_)) || isa.is_zero(value) => {
                    usize::try_from(offset)
                        .ok()
                        .filter(|field| unset.contains(field))
                }
                _ => None,
            }
        }));
    }
    fields
}

fn setter_placements(ix: &Index<'_>, new: &Func<'_>, unset: &[usize]) -> BTreeMap<usize, bool> {
    const SETTER: usize = 0x40;
    let (Some(this), Some(byte)) = (ix.isa.arg(1), ix.isa.arg(2)) else {
        return BTreeMap::new();
    };
    let setter = |callee: usize| {
        let func = ix.func(callee).ok().filter(|func| func.size() <= SETTER)?;
        let steps = func.steps();
        let field = steps.iter().find_map(|step| match step.op {
            Op::Store {
                value: Value::Reg(value),
                base,
                offset,
                size: 1,
            } if base == this && value == byte => usize::try_from(offset).ok(),
            _ => None,
        })?;
        let copied = steps.iter().any(|step| {
            matches!(step.op, Op::Imm { reg, value } if reg == byte
            && usize::try_from(value).is_ok_and(|size| size > field))
        });
        (copied && field > 0x100 && unset.contains(&field)).then_some(field)
    };
    let mut placements = BTreeMap::<usize, bool>::new();
    for caller in new.callers().iter() {
        flow::walk(ix.isa, &caller.steps(), |_, step, regs| {
            if let Op::Call(callee) = step.op
                && let Some(field) = setter(callee)
            {
                *placements.entry(field).or_default() |=
                    matches!(regs[usize::from(byte)], Val::Imm(_));
            }
        });
    }
    placements
}

fn placement(isa: Isa, func: &Func<'_>, simd: bool) -> Option<(Vec<usize>, usize, Value)> {
    let pairs = copy_regs(isa)?;
    let steps = func.steps();
    steps.iter().enumerate().find_map(|(at, step)| {
        let Op::Imm { reg, value } = step.op else {
            return None;
        };
        let &(destination, _) = pairs.iter().find(|&&(_, length)| length == reg)?;
        let field = isize::try_from(value).ok().filter(|&field| field > 0x100)?;
        let (base, start) = match isa {
            Isa::Aarch64 => steps[..at]
                .iter()
                .rev()
                .take(4)
                .find_map(|step| match step.op {
                    Op::Offset { reg, base, offset } if reg == destination => {
                        Some((Some(base), offset))
                    }
                    _ => None,
                })?,
            _ => (None, 0),
        };
        let byte = start.checked_add(field)?;
        let (source, reach) = match isa {
            Isa::Aarch64 if simd => {
                let from = isa.arg(1)?;
                let source = steps[..at]
                    .iter()
                    .rev()
                    .take(4)
                    .find_map(|step| match step.op {
                        Op::Offset { reg, base, offset } if reg == from => {
                            Some((base, offset.checked_add(field)?))
                        }
                        _ => None,
                    });
                (source, 32)
            }
            _ => (None, 8),
        };
        let (store, stored) = steps.iter().enumerate().skip(at + 1).take(reach).find_map(
            |(index, step)| match step.op {
                Op::Store {
                    value,
                    base: b,
                    offset,
                    size: 1,
                } if (offset == byte && base.is_none_or(|base| base == b))
                    || source == Some((b, offset)) =>
                {
                    Some((index, value))
                }
                _ => None,
            },
        )?;
        let stored = match stored {
            _ if isa.is_zero(stored) => Value::Imm(0),
            Value::Reg(held) => steps[at + 1..store]
                .iter()
                .rev()
                .find_map(|step| match step.op {
                    Op::Imm { reg, value } if reg == held => Some(Value::Imm(value)),
                    _ => None,
                })
                .unwrap_or(stored),
            Value::Imm(_) => stored,
        };
        let copy = steps[at + 1..]
            .iter()
            .take(3)
            .find_map(|step| match step.op {
                Op::Call(callee) => Some(callee),
                _ => None,
            });
        let calls = steps[..at]
            .iter()
            .rev()
            .take(12)
            .filter_map(|step| match step.op {
                Op::Call(callee) if Some(callee) != copy => Some(callee),
                _ => None,
            })
            .collect::<Vec<_>>();
        Some((calls, usize::try_from(field).ok()?, stored))
    })
}

fn unset_bytes(ix: &Index<'_>, new: &Func<'_>, simd: bool) -> Vec<usize> {
    let isa = ix.isa;
    let mut held = HashMap::new();
    let mut vectors = HashMap::new();
    let mut moved = HashMap::new();
    let mut unset = Vec::new();
    let mut set = |offset: isize, value: u64, size: u8| {
        unset.extend((0..usize::from(size)).filter_map(|byte| {
            let shifted = value.checked_shr(u32::try_from(byte * 8).ok()?)?;
            (shifted & 0xFF == 0xFF).then(|| usize::try_from(offset).ok()?.checked_add(byte))?
        }));
    };
    for step in new.flat_steps() {
        match step.op {
            Op::Imm { reg, value } => {
                held.insert(reg, value);
            }
            Op::VecGlobal { reg, target, size } => {
                let value = ix
                    .image
                    .read(target, usize::from(size))
                    .and_then(|bytes| bytes.try_into().ok())
                    .map(u64::from_le_bytes);
                match value {
                    Some(value) => vectors.insert(reg, value),
                    None => vectors.remove(&reg),
                };
            }
            Op::VecLoad { reg, .. } => {
                vectors.remove(&reg);
            }
            Op::VecLoadPair { regs, .. } => {
                for reg in regs {
                    vectors.remove(&reg);
                }
            }
            Op::VecStore {
                value,
                base,
                offset,
                size: 8,
            } if simd => {
                let Some(offset) = offset.checked_add(moved.get(&base).copied().unwrap_or(0))
                else {
                    continue;
                };
                if let Some(&value) = vectors.get(&value) {
                    set(offset, value, 8);
                }
            }
            Op::Other | Op::Call(_) => vectors.clear(),
            Op::Offset { reg, base, offset } if base != isa.sp() => {
                moved.insert(reg, offset);
            }
            Op::Store {
                value,
                base,
                offset,
                size,
            } => {
                let Some(offset) = offset.checked_add(moved.get(&base).copied().unwrap_or(0))
                else {
                    continue;
                };
                let value = match value {
                    Value::Imm(value) => Some(value),
                    Value::Reg(reg) => held.get(&reg).copied(),
                };
                let Some(value) = value else {
                    continue;
                };
                set(offset, value, size);
            }
            _ => {}
        }
    }
    unset
}

fn inner_copy(ix: &Index<'_>, new: &Func<'_>) -> Option<(usize, usize)> {
    let pairs = copy_regs(ix.isa)?;
    let steps = new.flat_steps();
    let copies = steps.iter().enumerate().filter_map(|(at, step)| {
        let Op::Offset { reg, offset, .. } = step.op else {
            return None;
        };
        let size = steps[at + 1..]
            .iter()
            .take(4)
            .find_map(|step| match step.op {
                Op::Imm { reg: held, value } if pairs.contains(&(reg, held)) => {
                    usize::try_from(value).ok()
                }
                _ => None,
            })?;
        Some((usize::try_from(offset).ok()?, size))
    });
    copies.max_by_key(|&(_, size)| size)
}

fn inner_block(ix: &Index<'_>, new: &Func<'_>) -> Option<(usize, usize)> {
    inner_copy(ix, new).or_else(|| moved_block(ix.isa, &new.flat_steps()))
}

pub(super) fn moved_block(isa: Isa, steps: &[Step]) -> Option<(usize, usize)> {
    let mut pieces = moved_pieces(isa, steps);
    pieces.sort_unstable();
    let mut best = None::<(isize, isize)>;
    let mut run = None::<((Reg, Reg, isize), isize, isize)>;
    for &(root, from, distance, offset, size) in &pieces {
        let block = (root, from, distance);
        let end = offset + isize::from(size);
        run = match run {
            Some((held, start, until)) if held == block && offset == until => {
                Some((held, start, end))
            }
            _ => Some((block, offset, end)),
        };
        if let Some((_, start, until)) = run
            && best.is_none_or(|(low, high)| until - start > high - low)
        {
            best = Some((start, until));
        }
    }
    let (start, end) = best?;
    Some((
        usize::try_from(start).ok()?,
        usize::try_from(end - start).ok()?,
    ))
}

fn moved_pieces(isa: Isa, steps: &[Step]) -> Vec<(Reg, Reg, isize, isize, u8)> {
    let sp = isa.sp();
    let mut loaded = HashMap::<(bool, Reg), (Reg, isize, u8)>::new();
    let mut derived = HashMap::<Reg, (Reg, isize)>::new();
    let mut pieces = Vec::new();
    for step in steps {
        for reg in 0..31 {
            if step.writes & 1 << reg != 0 {
                loaded.remove(&(false, reg));
                derived.remove(&reg);
            }
        }
        let mut piece = |value: (bool, Reg), base: Reg, offset: isize, size: u8| {
            let (root, by) = derived.get(&base).copied().unwrap_or((base, 0));
            if let Some(&(from, at, bytes)) = loaded.get(&value)
                && bytes == size
                && root != sp
                && let Some(offset) = offset.checked_add(by)
            {
                pieces.push((root, from, offset - at, offset, size));
            }
        };
        match step.op {
            Op::Move { dst, src } => {
                derived.insert(dst, derived.get(&src).copied().unwrap_or((src, 0)));
            }
            Op::Offset { reg, base, offset } => {
                match derived.get(&base).copied() {
                    Some((root, by)) => derived.insert(reg, (root, by + offset)),
                    None => derived.insert(reg, (base, offset)),
                };
            }
            Op::Load {
                reg,
                base,
                offset,
                size: 8,
            } => {
                loaded.insert((false, reg), (base, offset, 8));
            }
            Op::VecLoad {
                reg,
                base,
                offset,
                size,
            } => {
                loaded.insert((true, reg), (base, offset, size));
            }
            Op::VecLoadPair {
                regs: [first, second],
                base,
                offset,
                size,
            } => {
                loaded.insert((true, first), (base, offset, size));
                loaded.insert((true, second), (base, offset + isize::from(size), size));
            }
            Op::Store {
                value: Value::Reg(value),
                base,
                offset,
                size,
            } => piece((false, value), base, offset, size),
            Op::VecStore {
                value,
                base,
                offset,
                size,
            } => piece((true, value), base, offset, size),
            Op::VecStorePair {
                values: [first, second],
                base,
                offset,
                size,
            } => {
                piece((true, first), base, offset, size);
                piece((true, second), base, offset + isize::from(size), size);
            }
            Op::Call(_) => {
                let kept = |reg: Reg| isa.caller_saved() & 1 << reg == 0;
                loaded.retain(|&(vector, reg), _| !vector && kept(reg));
                derived.retain(|&reg, _| kept(reg));
            }
            Op::Other => loaded.retain(|&(vector, _), _| !vector),
            _ => {}
        }
    }
    pieces
}
