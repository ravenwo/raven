use std::collections::HashMap;

use crate::{
    Found,
    index::{
        Index, Isa, Op, Reg, Step, Value,
        flow::{self, Regs, Val},
    },
    locate::{
        abi::{
            Abi,
            Arg::{Ptr, Scalar},
        },
        rail,
        scale_fade::ScaleFadeLayout,
    },
    one,
};

pub const MEDIA_BADGE: &[u8] = b"guild-folder-media-badge";
pub const FOLDER: &[u8] = b"folder";
const MAX_SOURCE: isize = 0x40;
const GRID_SITES: usize = 2;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct FolderGrid {
    pub grid: usize,
    pub layer: usize,
    pub args: Option<usize>,
    pub mask_size: usize,
    pub layout: LayerLayout,
    pub source: usize,
    pub folder_id: FolderId,
    pub id: Option<IdLayout>,
    pub takes_name: bool,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct IdLayout {
    pub tag_at: usize,
    pub tag: u8,
    pub key_at: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FolderId {
    Ctor(usize),
    Inline,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct LayerLayout {
    pub size: usize,
    pub source: usize,
    pub fields: usize,
    pub image: u16,
}

pub const FIELDS: usize = 9;
pub const MASK_SIZES: [usize; 2] = [0x1B8, 0x1E0];
pub const SOURCE_BYTES: usize = 0x20;
pub const LAYER_BYTES: usize = 0x40;
pub const ID_BYTES: usize = 0x80;

impl FolderGrid {
    pub fn check(
        &self,
        isa: Isa,
        fade: impl FnOnce() -> Found<ScaleFadeLayout>,
    ) -> Found<IdLayout> {
        let name = if self.takes_name { 2 } else { 0 };
        let args = match isa {
            Isa::X86_64 { win64: true } => Some(10 + name),
            Isa::X86_64 { win64: false } => Some(9 + name),
            Isa::Aarch64 if self.takes_name => Some(8 + name),
            Isa::Aarch64 => None,
            Isa::Thumb2 => return Err("no folder grid on Thumb-2".to_owned()),
        };
        if self.args != args {
            return Err(format!(
                "the folder grid reads {:?} arguments, not {args:?}",
                self.args
            ));
        }
        if !MASK_SIZES.contains(&self.mask_size) {
            return Err(format!(
                "the folder mask is {:#x} bytes, not one of {MASK_SIZES:#x?}",
                self.mask_size
            ));
        }
        let layout = &self.layout;
        if layout.source != SOURCE_BYTES
            || layout.size > LAYER_BYTES
            || !(layout.source..=layout.source + 4).contains(&layout.fields)
            || layout.fields + 2 * FIELDS > layout.size
        {
            return Err(format!(
                "a layer is {:#x} bytes from a {:#x} byte source with fields at {:#x}, not up to \
             {LAYER_BYTES:#x} from {SOURCE_BYTES:#x}",
                layout.size, layout.source, layout.fields
            ));
        }
        let id = if let Some(id) = self.id {
            id
        } else {
            let fade = fade()?;
            IdLayout {
                tag_at: fade.element_id_tag_off,
                tag: fade.element_id_tag,
                key_at: fade.element_id_key,
            }
        };
        for (at, len) in [(id.tag_at, 1), (id.key_at, 8)] {
            if at.checked_add(len).is_none_or(|end| end > ID_BYTES) {
                return Err(format!(
                    "an ElementId field at {at:#x} is past {ID_BYTES:#x}"
                ));
            }
        }
        Ok(id)
    }
}

#[derive(Clone, Copy)]
struct Put {
    at: isize,
    size: u8,
    value: Option<u64>,
}

pub fn folder_grid(ix: &Index<'_>, img_new: usize) -> Found<FolderGrid> {
    const NAME_REACH: usize = 0x80;
    const OUTLINED: usize = 12;
    let folders = rail::loader(ix, rail::FOLDER)?;
    let loads = ix
        .text(MEDIA_BADGE)
        .into_iter()
        .flat_map(|at| ix.loads_of(at..at + 1))
        .flat_map(|(site, _)| match ix.function(site) {
            Some(stub) if ix.outlined(stub.start, OUTLINED).is_some() => ix.call_sites(stub.start),
            _ => vec![site],
        })
        .collect::<Vec<_>>();
    let called_from_folders = |func: usize| {
        ix.func(func).is_ok_and(|func| {
            let sites = func.flat_call_sites();
            sites.len() == GRID_SITES
                && sites
                    .iter()
                    .all(|&site| ix.function(site).is_some_and(|func| func.start == folders))
        })
    };
    let folder_calls = ix.func(folders)?.calls_at();
    let mut named = loads
        .iter()
        .filter(|&&site| ix.function(site).is_some_and(|func| func.start == folders))
        .map(|&load| {
            folder_calls
                .iter()
                .find(|&&(site, _)| site > load)
                .filter(|&&(site, _)| site - load <= NAME_REACH)
                .map(|&(_, callee)| callee)
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    named.sort_unstable();
    named.dedup();
    named.retain(|&callee| called_from_folders(callee));
    let mut loaders = loads
        .iter()
        .filter_map(|&site| ix.function(site).map(|func| func.start))
        .filter(|&loader| loader != folders && called_from_folders(loader))
        .collect::<Vec<_>>();
    loaders.sort_unstable();
    loaders.dedup();
    let takes_name = !named.is_empty();
    let grids = if takes_name { named } else { loaders };
    let grid = one(
        &format!("the folder grid {folders:#x} calls from {GRID_SITES} places"),
        &grids,
    )?;
    crate::locate::entry_hookable(ix, grid)?;

    let (layer, mut layout) = layer_push(ix, grid)?;
    let (size, mask_size) = push_sizes(ix, layer)?;
    let least = layout.fields + 2 * FIELDS;
    if size < least {
        return Err(format!(
            "{layer:#x} copies {size:#x} bytes of a layer sized at {least:#x} or more"
        ));
    }
    layout.size = size;
    let (folder_id, inline_id) = folder_id(ix, folders, grid)?;
    let source = source_from_str(ix, img_new, layout.source)?;
    Abi::sret(&[Ptr, Scalar]).check(ix, "folder icon source", source)?;
    if let FolderId::Ctor(ctor) = folder_id {
        Abi::sret(&[Ptr, Scalar, Scalar]).check(ix, "folder id", ctor)?;
    }
    Ok(FolderGrid {
        grid,
        args: crate::locate::stack_arity(ix, &ix.func(grid)?),
        layer,
        mask_size,
        layout,
        source,
        folder_id,
        id: match folder_id {
            FolderId::Inline => inline_id,
            _ if ix.isa == Isa::Aarch64 => None,
            FolderId::Ctor(ctor) => Some(id_layout(ix, ctor)?),
        },
        takes_name,
    })
}

fn layer_push(ix: &Index<'_>, grid: usize) -> Found<(usize, LayerLayout)> {
    layer_push_in(ix, grid, false).or_else(|err| layer_push_in(ix, grid, true).map_err(|_| err))
}

fn layer_push_in(ix: &Index<'_>, grid: usize, through: bool) -> Found<(usize, LayerLayout)> {
    const RDI: Reg = 7;
    const RSI: Reg = 6;
    const RCX: Reg = 1;
    let isa = ix.isa;
    let (Some(out), Some(this), Some(arg)) = (isa.slot(), isa.slot_arg(0), isa.slot_arg(1)) else {
        return Err("no registers for a layer push".to_owned());
    };
    let steps = ix.func(grid)?.flat_steps();
    let mut puts = Vec::<Put>::new();
    let mut moved = Vec::<(isize, isize)>::new();
    let mut found = Vec::new();
    flow::walk(isa, &steps, |_, step, regs| {
        let val = |reg: Reg| regs[usize::from(reg)];
        for (at, size, value) in frame_stores(step, regs) {
            let imm = match value {
                Val::Imm(imm) => Some(imm),
                _ => None,
            };
            puts.push(Put {
                at,
                size,
                value: imm,
            });
            if let (Op::Store { .. }, Val::Spilled { slot, bias: 0 }) = (step.op, value) {
                moved.push((at, slot));
            }
        }
        match step.op {
            Op::Call(callee) => {
                if let (Val::Stack(_), Val::Stack(_), Val::Stack(slot)) =
                    (val(out), val(this), val(arg))
                {
                    let mut layouts = layer_layouts(&puts, slot);
                    if layouts.is_empty()
                        && let Some(from) = built_at(&moved, slot)
                    {
                        layouts = layer_layouts(&puts, from);
                    }
                    if !layouts.is_empty() {
                        found.push((callee, layouts));
                    }
                }
                if through {
                    setter_puts(ix, callee, regs, &mut puts);
                } else {
                    puts.clear();
                    moved.clear();
                }
            }
            _ if through && flow::calls(step) => {}
            _ if flow::calls(step) => {
                puts.clear();
                moved.clear();
            }
            _ if crate::locate::rep_movsb(ix, step) => {
                if let (Val::Stack(to), Val::Stack(from), Val::Imm(len)) =
                    (val(RDI), val(RSI), val(RCX))
                {
                    let words = usize::try_from(len).map_or(0, |len| len.min(LAYER_BYTES) / 8);
                    moved.extend(
                        (0..)
                            .step_by(8)
                            .take(words)
                            .map(|past: isize| (to + past, from + past)),
                    );
                }
            }
            _ => {}
        }
    });
    match &found[..] {
        [(push, layouts)] => Ok((
            *push,
            one(&format!("the layer layout {grid:#x} pushes"), layouts)?,
        )),
        _ => Err(format!(
            "{grid:#x} pushes {} layers built in its frame",
            found.len()
        )),
    }
}

fn setter_puts(ix: &Index<'_>, callee: usize, regs: &Regs, puts: &mut Vec<Put>) {
    const LEAF: usize = 0x80;
    let Some(func) = ix.func(callee).ok().filter(|func| func.size() <= LEAF) else {
        return;
    };
    let steps = func.steps();
    if steps.iter().any(flow::calls) {
        return;
    }
    let mut slots = HashMap::<Reg, isize>::new();
    for index in 0..3 {
        if let Some(reg) = ix.isa.arg(index)
            && let Val::Stack(at) = regs[usize::from(reg)]
        {
            slots.insert(reg, at);
        }
    }
    let mut loaded = HashMap::<Reg, (isize, u8)>::new();
    let mut imms = HashMap::<Reg, u64>::new();
    for step in &steps {
        match step.op {
            Op::Move { dst, src } => {
                match slots.get(&src) {
                    Some(&at) => slots.insert(dst, at),
                    None => slots.remove(&dst),
                };
                loaded.remove(&dst);
                imms.remove(&dst);
                continue;
            }
            Op::Imm { reg, value } => {
                imms.insert(reg, value);
                continue;
            }
            Op::Load {
                reg,
                base,
                offset,
                size,
            } => {
                if let Some(&at) = slots.get(&base) {
                    loaded.insert(reg, (at + offset, size));
                }
                continue;
            }
            Op::Store {
                base,
                offset,
                size,
                value,
            } => {
                let Some(&at) = slots.get(&base) else {
                    continue;
                };
                let to = at + offset;
                let value = match value {
                    Value::Imm(value) => Some(value),
                    Value::Reg(reg) => {
                        if let Some(&(from, _)) = loaded.get(&reg).filter(|&&(_, len)| len == size)
                        {
                            copy_puts(puts, from, to, size);
                            continue;
                        }
                        imms.get(&reg).copied()
                    }
                };
                puts.push(Put {
                    at: to,
                    size,
                    value,
                });
                continue;
            }
            _ => {}
        }
        for reg in 0..16 {
            if step.writes & 1 << reg != 0 {
                slots.remove(&reg);
                loaded.remove(&reg);
                imms.remove(&reg);
            }
        }
    }
}

fn copy_puts(puts: &mut Vec<Put>, from: isize, to: isize, len: u8) {
    let end = from + isize::from(len);
    let copied = puts
        .iter()
        .filter(|put| put.at < end && from < put.at + isize::from(put.size))
        .filter_map(|put| {
            let start = put.at.max(from);
            let stop = (put.at + isize::from(put.size)).min(end);
            let whole = start == put.at && stop == put.at + isize::from(put.size);
            Some(Put {
                at: start - from + to,
                size: u8::try_from(stop - start).ok()?,
                value: put.value.filter(|_| whole),
            })
        })
        .collect::<Vec<_>>();
    if copied.is_empty() {
        puts.push(Put {
            at: to,
            size: len,
            value: None,
        });
    } else {
        puts.extend(copied);
    }
}

fn built_at(moved: &[(isize, isize)], slot: isize) -> Option<isize> {
    let end = slot.checked_add_unsigned(LAYER_BYTES)?;
    let mut deltas = moved
        .iter()
        .filter(|&&(to, _)| (slot..end).contains(&to))
        .map(|&(to, from)| to - from);
    let delta = deltas.next()?;
    deltas.all(|other| other == delta).then_some(slot - delta)
}

fn layer_layouts(puts: &[Put], slot: isize) -> Vec<LayerLayout> {
    let last = |offset: isize, size: u8| {
        let (start, end) = (slot + offset, slot + offset + isize::from(size));
        puts.iter()
            .rev()
            .find(|put| put.at < end && start < put.at + isize::from(put.size))
            .map(|put| (put, start, end))
    };
    let at = |offset: isize, size: u8| {
        last(offset, size)
            .filter(|&(put, start, _)| put.at == start && put.size == size)
            .map(|(put, ..)| put)
    };
    let covered = |offset: isize| {
        last(offset, 2).is_some_and(|(put, start, end)| {
            put.at <= start && end <= put.at + isize::from(put.size)
        })
    };
    (8..=MAX_SOURCE)
        .step_by(8)
        .flat_map(|source| [(source, source), (source, source + 4)])
        .filter_map(|(source, fields)| {
            let image = u16::try_from(at(fields, 2)?.value?).ok()?;
            if !(1..=6).all(|field| covered(fields + 2 * field)) {
                return None;
            }
            let extent = at(fields + 14, 4)?.value?;
            let (width, height) = (extent & 0xFFFF, extent >> 16);
            if width != height || width == 0 {
                return None;
            }
            Some(LayerLayout {
                size: 0,
                source: usize::try_from(source).ok()?,
                fields: usize::try_from(fields).ok()?,
                image,
            })
        })
        .collect()
}

fn push_sizes(ix: &Index<'_>, push: usize) -> Found<(usize, usize)> {
    let isa = ix.isa;
    let (Some(out), Some(this), Some(layer)) = (isa.slot(), isa.slot_arg(0), isa.slot_arg(1))
    else {
        return Err("no registers for a layer push".to_owned());
    };
    let (Some(dst), Some(src), Some(len)) = (isa.arg(0), isa.arg(1), isa.arg(2)) else {
        return Err("no registers for a copy".to_owned());
    };
    let func = ix.func(push)?;
    let steps = func.steps();
    let read = reach(isa, &steps, layer, false)
        .ok_or_else(|| format!("{push:#x} reads no layer, or before it"))?;
    let calls_out = |step: &Step| {
        flow::calls(step)
            || matches!(step.op, Op::Jump(target) if !(func.start..func.end).contains(&target))
    };
    let carries = |entry: Reg, arg: Reg| {
        let mut carried = Vec::with_capacity(steps.len());
        flow::follow(isa, &steps, entry, |step, holds| {
            carried.push(calls_out(step) && holds(arg));
        });
        carried
    };
    let copies = carries(out, dst)
        .into_iter()
        .zip(carries(this, src))
        .map(|(into_slot, from_self)| into_slot && from_self)
        .collect::<Vec<_>>();
    let mut lengths = Vec::new();
    flow::walk(isa, &steps, |index, _, regs| {
        if copies.get(index) == Some(&true) {
            lengths.push(match regs[usize::from(len)] {
                Val::Imm(value) => usize::try_from(value).ok(),
                _ => None,
            });
        }
    });
    let mask = one(&format!("the copy of self {push:#x} returns"), &lengths)?
        .ok_or_else(|| format!("{push:#x} copies self by no constant length"))?;
    Ok((read, mask))
}

fn source_from_str(ix: &Index<'_>, img_new: usize, bytes: usize) -> Found<usize> {
    let isa = ix.isa;
    let (Some(out), Some(ptr), Some(len)) = (isa.slot(), isa.slot_arg(0), isa.slot_arg(1)) else {
        return Err("no registers for a string".to_owned());
    };
    let steps = ix.func(img_new)?.flat_steps();
    let takes = |reg: Reg| {
        let mut sites = Vec::new();
        let mut index = 0;
        flow::follow(isa, &steps, reg, |step, holds| {
            if matches!(step.op, Op::Call(_)) && holds(reg) {
                sites.push(index);
            }
            index += 1;
        });
        sites
    };
    let lens = takes(len);
    let strings = takes(ptr)
        .into_iter()
        .filter(|site| lens.contains(site))
        .collect::<Vec<_>>();
    let mut sized = Vec::new();
    flow::walk(isa, &steps, |index, step, regs| {
        if let Op::Call(callee) = step.op
            && strings.contains(&index)
            && matches!(regs[usize::from(out)], Val::Stack(_))
            && ix
                .func(callee)
                .is_ok_and(|func| reach(isa, &func.steps(), out, true) == Some(bytes))
        {
            sized.push(callee);
        }
    });
    sized.sort_unstable();
    sized.dedup();
    one(
        &format!(
            "the source {img_new:#x} builds, of {} calls taking its string",
            strings.len()
        ),
        &sized,
    )
}

fn reach(isa: Isa, steps: &[Step], reg: Reg, stores: bool) -> Option<usize> {
    let mut end = 0;
    let mut before = false;
    flow::follow(isa, steps, reg, |step, holds| {
        let (store, base, offset, bytes) = match step.op {
            Op::Load {
                base, offset, size, ..
            } => (false, base, offset, isize::from(size)),
            Op::Store {
                base, offset, size, ..
            } => (true, base, offset, isize::from(size)),
            Op::LoadPair {
                base, offset, size, ..
            } => (false, base, offset, 2 * isize::from(size)),
            Op::StorePair {
                base, offset, size, ..
            } => (true, base, offset, 2 * isize::from(size)),
            _ => return,
        };
        if store == stores && holds(base) {
            before |= offset < 0;
            end = end.max(offset + bytes);
        }
    });
    usize::try_from(end).ok().filter(|&end| !before && end > 0)
}

fn folder_id(ix: &Index<'_>, folders: usize, grid: usize) -> Found<(FolderId, Option<IdLayout>)> {
    let isa = ix.isa;
    let (Some(out), Some(ptr), Some(len)) = (isa.slot(), isa.slot_arg(0), isa.slot_arg(1)) else {
        return Err("no registers for an element id".to_owned());
    };
    let name = |at: usize| ix.image.read(at, FOLDER.len()) == Some(FOLDER);
    let steps = ix.func(folders)?.flat_steps();
    let mut built = Vec::new();
    let mut named = Vec::new();
    flow::walk(isa, &steps, |_, step, regs| {
        let Op::Call(callee) = step.op else {
            return;
        };
        let val = |reg: Reg| regs[usize::from(reg)];
        match (val(out), val(ptr), val(len)) {
            (Val::Stack(slot), Val::Addr(at), Val::Imm(n))
                if n == FOLDER.len() as u64 && name(at) =>
            {
                built.push((callee, slot));
            }
            (_, Val::Stack(id), _) if callee == grid => named.push(id),
            _ => {}
        }
    });
    let mut ctors = built
        .iter()
        .filter(|&&(_, slot)| named.contains(&slot))
        .map(|&(callee, _)| callee)
        .collect::<Vec<_>>();
    ctors.sort_unstable();
    ctors.dedup();
    if ctors.is_empty() {
        return inline_id(ix, &steps, &named).map(|id| (FolderId::Inline, id));
    }
    one("the folder id the grid is named with", &ctors).map(|ctor| (FolderId::Ctor(ctor), None))
}

fn inline_id(ix: &Index<'_>, steps: &[Step], named: &[isize]) -> Found<Option<IdLayout>> {
    const ID_REACH: isize = 0x40;
    let isa = ix.isa;
    let first = isa.arg(0).ok_or("no argument registers")?;
    let name = |at: usize| ix.image.read(at, FOLDER.len()) == Some(FOLDER);
    let mut tags = Vec::new();
    let mut keys = Vec::new();
    let mut id_slots = Vec::new();
    let mut filled = Vec::new();
    let mut read_back = Vec::new();
    let mut finishes = Vec::new();
    let mut texts = Vec::new();
    flow::walk(isa, steps, |_, step, regs| {
        match step.op {
            Op::Load {
                base,
                offset,
                size: 8,
                ..
            } => {
                if let Val::Stack(at) = regs[usize::from(base)] {
                    read_back.push(at + offset);
                }
            }
            Op::Call(target) => {
                if let Val::Stack(at) = regs[usize::from(first)] {
                    let words = passes_first_word(ix, target);
                    if words.is_empty() {
                        finishes.push((at, target));
                    }
                    filled.extend(words.into_iter().map(|word| at + word));
                }
            }
            _ => {}
        }
        for (at, size, value) in frame_stores(step, regs) {
            if matches!(value, Val::Addr(text) if name(text)) {
                texts.push(at);
            }
            let text = match value {
                Val::Addr(text) => name(text),
                Val::Spilled { slot, bias: 0 } => texts.contains(&slot),
                _ => false,
            };
            for &slot in named {
                match (at - slot, size, value) {
                    (0, 1, Val::Imm(tag)) => tags.push((slot, tag)),
                    (1..ID_REACH, 8, _) if text => id_slots.push(slot),
                    (key @ 1..ID_REACH, 8, Val::Unknown) => keys.push((slot, key)),
                    _ => {}
                }
            }
        }
    });
    let hashed = |slot: &isize| {
        read_back.contains(slot)
            || finishes
                .iter()
                .any(|&(at, finish)| reads_word(ix, finish, slot - at))
    };
    if !filled.iter().any(hashed) {
        return Err("the folder id is built by no call and hashed by no pass-through write".into());
    }
    id_slots.sort_unstable();
    id_slots.dedup();
    let slot = one("the folder id built in place", &id_slots)?;
    let Some(&(_, tag)) = tags.iter().find(|&&(at, _)| at == slot) else {
        return Ok(None);
    };
    let key = keys
        .iter()
        .filter(|&&(at, _)| at == slot)
        .map(|&(_, key)| key)
        .min()
        .ok_or("the folder id's hash store")?;
    Ok(Some(IdLayout {
        tag_at: 0,
        tag: u8::try_from(tag).map_err(|_| format!("the folder id has tag {tag:#x}"))?,
        key_at: usize::try_from(key).map_err(|err| err.to_string())?,
    }))
}

fn frame_stores(step: &Step, regs: &Regs) -> Vec<(isize, u8, Val)> {
    let val = |value: Value| {
        known(value, regs).map_or_else(
            || match value {
                Value::Reg(reg) => regs[usize::from(reg)],
                Value::Imm(imm) => Val::Imm(imm),
            },
            Val::Imm,
        )
    };
    match step.op {
        Op::Store {
            base,
            offset,
            size,
            value,
        } => match regs[usize::from(base)] {
            Val::Stack(at) => vec![(at + offset, size, val(value))],
            _ => Vec::new(),
        },
        Op::StorePair {
            base,
            offset,
            size,
            values,
        } => {
            let Val::Stack(at) = regs[usize::from(base)] else {
                return Vec::new();
            };
            values
                .into_iter()
                .zip([0, isize::from(size)])
                .map(|(reg, past)| (at + offset + past, size, val(Value::Reg(reg))))
                .collect()
        }
        _ => Vec::new(),
    }
}

fn reads_word(ix: &Index<'_>, finish: usize, offset: isize) -> bool {
    const SMALL: usize = 0x100;
    let Some(first) = ix.isa.arg(0) else {
        return false;
    };
    let Some(func) = ix.func(finish).ok().filter(|func| func.size() <= SMALL) else {
        return false;
    };
    let mut found = false;
    flow::follow(ix.isa, &func.flat_steps(), first, |step, holds| {
        found |= matches!(step.op, Op::Load { base, offset: at, size: 8, .. }
         if holds(base) && at == offset);
    });
    found
}

fn passes_first_word(ix: &Index<'_>, write: usize) -> Vec<isize> {
    const SMALL: usize = 0x100;
    let (Some(first), Some(second)) = (ix.isa.arg(0), ix.isa.arg(1)) else {
        return Vec::new();
    };
    let Some(func) = ix.func(write).ok().filter(|func| func.size() <= SMALL) else {
        return Vec::new();
    };
    let steps = func.flat_steps();
    let mut into = Vec::new();
    let mut index = 0;
    flow::follow(ix.isa, &steps, first, |step, holds| {
        if let Op::Store {
            base,
            offset,
            size: 8,
            value: Value::Reg(reg),
        } = step.op
            && holds(base)
            && offset > 0
        {
            into.push((index, reg, offset));
        }
        index += 1;
    });
    let mut found = Vec::new();
    index = 0;
    flow::follow(ix.isa, &steps, second, |_, holds| {
        found.extend(
            into.iter()
                .filter(|&&(at, reg, _)| at == index && holds(reg))
                .map(|&(.., offset)| offset),
        );
        index += 1;
    });
    found
}

fn id_layout(ix: &Index<'_>, ctor: usize) -> Found<IdLayout> {
    let isa = ix.isa;
    let slot = isa.slot().ok_or("no return slot register")?;
    let ret = isa.ret();
    let steps = ix.func(ctor)?.flat_steps();
    let mut through = Vec::new();
    let mut index = 0;
    flow::follow(isa, &steps, slot, |step, holds| {
        if let Op::Store { base, .. } = step.op
            && holds(base)
        {
            through.push(index);
        }
        index += 1;
    });
    let mut tags = Vec::new();
    let mut keys = Vec::new();
    let mut returned = false;
    flow::walk(isa, &steps, |index, step, regs| {
        if let Op::Store {
            value,
            offset,
            size,
            ..
        } = step.op
            && through.contains(&index)
        {
            match (value, size, known(value, regs)) {
                (_, 1, Some(tag)) => tags.push((offset, tag)),
                (Value::Reg(reg), 8, None) if reg == ret && returned => keys.push(offset),
                _ => {}
            }
        }
        returned = flow::calls(step) || returned && step.writes & 1 << ret == 0;
    });
    let (tag_at, tag) = one(&format!("the ElementId tag {ctor:#x} writes"), &tags)?;
    let key_at = one(&format!("the ElementId hash {ctor:#x} writes"), &keys)?;
    Ok(IdLayout {
        tag_at: usize::try_from(tag_at)
            .map_err(|_| format!("{ctor:#x} writes a tag before its slot"))?,
        tag: u8::try_from(tag).map_err(|_| format!("{ctor:#x} writes tag {tag:#x}"))?,
        key_at: usize::try_from(key_at)
            .map_err(|_| format!("{ctor:#x} writes a hash before its slot"))?,
    })
}

fn known(value: Value, regs: &Regs) -> Option<u64> {
    match value {
        Value::Imm(value) => Some(value),
        Value::Reg(reg) => match regs[usize::from(reg)] {
            Val::Imm(value) => Some(value),
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Put, layer_layouts};

    const SLOT: isize = -0x100;

    fn layer() -> Vec<Put> {
        let put = |at: isize, size: u8, value: u64| Put {
            at: SLOT + at,
            size,
            value: Some(value),
        };
        let mut puts = vec![put(0x20, 2, 1)];
        puts.extend((0x22..0x2E).step_by(2).map(|at| put(at, 2, 0)));
        puts.push(put(0x2E, 4, 0x0013_0013));
        puts
    }

    #[test]
    fn a_field_holds_the_last_store_covering_exactly_it() {
        let mut puts = layer();
        puts.push(Put {
            at: SLOT + 0x38,
            size: 8,
            value: None,
        });
        puts.push(Put {
            at: SLOT + 0x2E,
            size: 4,
            value: Some(0x0030_0030),
        });
        let layouts = layer_layouts(&puts, SLOT);
        assert_eq!(layouts.len(), 1);
        assert_eq!(layouts[0].source, 0x20);
        assert_eq!(layouts[0].fields, 0x20);
    }

    #[test]
    fn radii_stored_at_once_after_a_gap_still_read() {
        let put = |at: isize, size: u8, value: Option<u64>| Put {
            at: SLOT + at,
            size,
            value,
        };
        let puts = [
            put(0x24, 2, Some(1)),
            put(0x26, 8, None),
            put(0x2E, 2, None),
            put(0x30, 2, None),
            put(0x32, 4, Some(0x0013_0013)),
        ];
        let layouts = layer_layouts(&puts, SLOT);
        assert_eq!(layouts.len(), 1);
        assert_eq!((layouts[0].source, layouts[0].fields), (0x20, 0x24));
    }

    #[test]
    fn a_later_store_overlapping_a_field_rejects_the_layer() {
        let mut puts = layer();
        puts.push(Put {
            at: SLOT + 0x30,
            size: 2,
            value: Some(0),
        });
        assert!(layer_layouts(&puts, SLOT).is_empty());
    }
}
