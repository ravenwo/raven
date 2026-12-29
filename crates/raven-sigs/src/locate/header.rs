use raven_hook::arm64::Insn;

use crate::{
    Found,
    index::{
        Func, Index, Isa, Native, Op, Reg, Step, Value,
        flow::{self, Regs, Val},
    },
    locate::{clears, regs_of, rows},
    one, only,
};

const HEADER_APP_TAG: &[u8] = b"\x0fheader-app-tag-\xc0\x00";
pub const MAX_HEADER_BUILDERS: usize = 3;
const NODE_SVG: &[u8] = b"features_ui/partner.svg";
const ID_REACH: usize = 8;
const PUSH_REACH: usize = 24;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct MessageHeader {
    pub sites: Vec<HeaderSite>,
    pub child_node: usize,
    pub svg: NodeSvg,
}

impl MessageHeader {
    #[must_use]
    pub fn shared_producer(&self) -> Option<usize> {
        let users = |producer: usize| {
            self.sites
                .iter()
                .filter(|site| site.producer == Some(producer))
                .count()
        };
        self.sites
            .iter()
            .filter_map(|site| site.producer)
            .max_by_key(|&producer| users(producer))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HeaderSite {
    pub site: usize,
    pub builder: usize,
    pub producer: Option<usize>,
    pub slot: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NodeSvg {
    pub new: usize,
    pub push: usize,
    pub color: usize,
    pub size: usize,
}

const fn frame_reg(isa: Isa) -> Reg {
    match isa {
        Isa::X86_64 { win64: true } => 5,
        _ => isa.sp(),
    }
}

pub fn message_header(ix: &Index<'_>) -> Found<MessageHeader> {
    let anchor = one("header-app-tag template", &ix.text(HEADER_APP_TAG))?;
    let builders = ix.flat_loaders(anchor..anchor + 1);
    if !(2..=MAX_HEADER_BUILDERS).contains(&builders.len()) {
        return Err(format!(
            "the app tag template is loaded by {} functions",
            builders.len()
        ));
    }
    let starts = builders.iter().map(|func| func.start).collect::<Vec<_>>();
    let flat = builders
        .iter()
        .map(|func| (func.start, func.flat_steps()))
        .collect::<Vec<_>>();

    let child_nodes = flat
        .iter()
        .flat_map(|(_, steps)| steps)
        .filter_map(|step| match step.op {
            Op::Call(callee) => Some(callee),
            _ => None,
        })
        .filter(|&callee| is_child_node(ix, callee))
        .collect::<Vec<_>>();
    let child_node = only(child_nodes, "header child_node")?;

    let sites = flat
        .iter()
        .map(|(builder, steps)| name_site(ix, *builder, steps, &starts, child_node, anchor))
        .collect::<Found<Vec<_>>>()?;
    Ok(MessageHeader {
        sites,
        child_node,
        svg: node_svg(ix, child_node)?,
    })
}

fn is_child_node(ix: &Index<'_>, func: usize) -> bool {
    const HEAD: usize = 16;
    let Some(child) = ix.isa.arg(1) else {
        return false;
    };
    let Ok(func) = ix.func(func) else {
        return false;
    };
    let steps = func.leaf_steps().into_iter().take(HEAD).collect::<Vec<_>>();
    let regs = regs_of(ix, &steps);
    let stack = |at: usize, base: Reg| match regs[at][usize::from(base)] {
        Val::Stack(sp) => Some(sp),
        _ => None,
    };
    let mut tags = Vec::new();
    let mut handles = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let (value, base, offset, size) = if let Op::Store {
            value,
            base,
            offset,
            size,
        } = step.op
        {
            (value, base, offset, size)
        } else {
            let Some((base, offset, size)) = clears(ix, step) else {
                continue;
            };
            (Value::Imm(0), base, offset, size)
        };
        let Some(sp) = stack(at, base) else {
            continue;
        };
        if size == 4 && ix.isa.is_zero(value) {
            tags.push(sp + offset);
        } else if size == 8 && value == Value::Reg(child) {
            handles.push(sp + offset);
        }
    }
    tags.iter().any(|tag| handles.contains(&(tag + 8)))
}

fn feeder(isa: Isa, steps: &[Step], at: usize, reg: Reg) -> Option<(usize, usize)> {
    (0..at)
        .rev()
        .filter(|&from| flow::calls(&steps[from]))
        .find_map(|from| {
            let Op::Call(callee) = steps[from].op else {
                return None;
            };
            carries(isa, &steps[from + 1..], at - from - 1, isa.ret(), reg)
                .then_some((from, callee))
        })
}

fn carries(isa: Isa, steps: &[Step], at: usize, entry: Reg, reg: Reg) -> bool {
    let mut kept = false;
    flow::follow(isa, &steps[..=at], entry, |step, holds| {
        if step.at == steps[at].at {
            kept = holds(reg);
        }
    });
    kept
}

fn frame_at(isa: Isa, regs: &Regs) -> Option<isize> {
    match regs[usize::from(frame_reg(isa))] {
        Val::Stack(frame) => Some(frame),
        _ => None,
    }
}

type NameCall = (Step, Option<usize>, usize, Option<isize>);

fn only_builders(ix: &Index<'_>, builders: &[usize], producer: usize) -> Option<usize> {
    let callers = ix.func(producer).ok()?.flat_callers();
    let only = !callers.is_empty()
        && callers
            .iter()
            .all(|caller| builders.contains(&caller.start));
    only.then_some(callers.len())
}

fn name_source(
    ix: &Index<'_>,
    steps: &[Step],
    builders: &[usize],
    at: usize,
    reg: Reg,
) -> Option<(usize, usize)> {
    const CHAIN: usize = 3;
    let node = ix.isa.arg(0)?;
    let (mut from, mut producer) = feeder(ix.isa, steps, at, reg)?;
    for _ in 0..CHAIN {
        if let Some(callers) = only_builders(ix, builders, producer) {
            return Some((producer, callers));
        }
        (from, producer) = feeder(ix.isa, steps, from, node)?;
    }
    None
}

fn name_site(
    ix: &Index<'_>,
    builder: usize,
    steps: &[Step],
    builders: &[usize],
    child_node: usize,
    anchor: usize,
) -> Found<HeaderSite> {
    let isa = ix.isa;
    let child = isa.arg(1).ok_or("no argument registers")?;
    let regs = regs_of(ix, steps);
    let mut names = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        if step.op != Op::Call(child_node) {
            continue;
        }
        if let Some((producer, callers)) = name_source(ix, steps, builders, at, child) {
            names.push((*step, Some(producer), callers, frame_at(isa, &regs[at])));
        }
    }
    names.extend(helper_names(
        ix, builder, steps, &regs, builders, child_node,
    ));
    let most = names
        .iter()
        .map(|&(_, _, callers, _)| callers)
        .max()
        .unwrap_or(0);
    names.retain(|&(_, _, callers, _)| callers == most);
    let (call, producer, _, frame) = one("header name add", &names)?;
    if matches!(isa, Isa::X86_64 { .. }) && !rows::hookable(ix, &call) {
        return Err(format!(
            "the header name call at {:#x} cannot be hooked",
            call.at
        ));
    }
    let frame = frame.ok_or("the frame is unknown at the header name call")?;
    let id = id_at(steps, &regs, anchor)?;
    Ok(HeaderSite {
        site: call.at,
        builder,
        producer,
        slot: usize::try_from(id - frame)
            .map_err(|_| format!("header message id below the frame ({id:#x})"))?,
    })
}

fn helper_names(
    ix: &Index<'_>,
    builder: usize,
    steps: &[Step],
    regs: &[Regs],
    builders: &[usize],
    child_node: usize,
) -> Vec<NameCall> {
    let isa = ix.isa;
    let (Some(node), Some(child)) = (isa.arg(0), isa.arg(1)) else {
        return Vec::new();
    };
    let pushed = if matches!(isa, Isa::X86_64 { .. }) {
        8
    } else {
        0
    };
    let mut names = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        let Op::Call(helper) = step.op else {
            continue;
        };
        let Ok(helper) = ix.func(helper) else {
            continue;
        };
        let callers = helper.flat_callers();
        if callers.is_empty() || callers.iter().any(|caller| caller.start != builder) {
            continue;
        }
        let handed = (1..4)
            .filter_map(|index| {
                let arg = isa.arg(index)?;
                let (producer, users) = name_source(ix, steps, builders, at, arg)?;
                Some((arg, producer, users))
            })
            .collect::<Vec<_>>();
        if handed.is_empty() {
            continue;
        }
        let inner = helper.flat_steps();
        let inner_regs = regs_of(ix, &inner);
        let sp = match regs[at][usize::from(isa.sp())] {
            Val::Stack(sp) => Some(sp - pushed),
            _ => None,
        };
        for (site, call) in inner.iter().enumerate() {
            if call.op != Op::Call(child_node) {
                continue;
            }
            let fed = feeder(isa, &inner, site, child);
            let adds = |arg: Reg| {
                carries(isa, &inner, site, arg, child)
                    || fed.is_some_and(|(from, _)| carries(isa, &inner, from, arg, node))
            };
            let frame = sp
                .zip(frame_at(isa, &inner_regs[site]))
                .map(|(sp, at)| sp + at);
            for &(_, producer, users) in handed.iter().filter(|&&(arg, ..)| adds(arg)) {
                names.push((*call, Some(producer), users, frame));
            }
        }
    }
    names
}

fn id_at(steps: &[Step], regs: &[Regs], anchor: usize) -> Found<isize> {
    let template = steps
        .iter()
        .position(|step| matches!(step.op, Op::Addr { target, .. } if target == anchor))
        .ok_or("header app tag load not decoded")?;
    (template.saturating_sub(ID_REACH)..template)
        .rev()
        .find_map(|at| {
            let (reg, ..) = steps[at].op.stored_reg()?;
            match regs[at][usize::from(reg)] {
                Val::Stack(id) => Some(id),
                _ => None,
            }
        })
        .ok_or_else(|| "header message id slot not found".to_owned())
}

fn node_svg(ix: &Index<'_>, child_node: usize) -> Found<NodeSvg> {
    const CALL_REACH: usize = 12;
    let news = ix
        .text(NODE_SVG)
        .into_iter()
        .flat_map(|path| ix.loads_of(path..path + 1))
        .filter_map(|(site, _)| {
            let steps = ix.function(site)?.flat_steps();
            let at = steps.iter().position(|step| step.at == site)?;
            steps[at + 1..steps.len().min(at + CALL_REACH)]
                .iter()
                .find_map(|step| match step.op {
                    Op::Call(callee) => Some(callee),
                    _ => None,
                })
        })
        .filter(|&callee| !svg_zeroes(ix, callee).is_empty())
        .collect::<Vec<_>>();
    let new = only(news, "node svg_new")?;

    let mut pushes = ix
        .call_sites(new)
        .into_iter()
        .filter_map(|site| leaf_push(ix, &ix.function(site)?.leaf_steps(), site, new))
        .collect::<Vec<_>>();
    pushes.sort_unstable();
    pushes.dedup();
    let trees = ix.func(child_node)?.flat_callers();
    let score = |outlined: bool| {
        pushes
            .iter()
            .filter_map(|&(push, color)| {
                let size = leaf_size(ix, push, color, outlined).ok()?;
                let shared = ix.func(push).ok()?.flat_callers().and(&trees).len();
                Some((push, color, size, shared))
            })
            .collect::<Vec<_>>()
    };
    let mut scored = score(false);
    if scored.iter().all(|&(.., shared)| shared == 0) {
        scored = score(true);
    }
    let most = scored.iter().map(|&(.., shared)| shared).max().unwrap_or(0);
    let common = scored
        .into_iter()
        .filter(|&(.., shared)| shared == most && shared > 0)
        .map(|(push, color, size, _)| (push, color, size))
        .collect::<Vec<_>>();
    let (push, color, size) = one("node SVG leaf push", &common)?;
    if !svg_zeroes(ix, new).contains(&color) || !(4..size.saturating_sub(4)).contains(&color) {
        return Err(format!("node SVG color at {color:#x}"));
    }
    Ok(NodeSvg {
        new,
        push,
        color,
        size,
    })
}

fn svg_zeroes(ix: &Index<'_>, func: usize) -> Vec<usize> {
    const HEAD: usize = 24;
    let out = ix.isa.sret();
    let Ok(func) = ix.func(func) else {
        return Vec::new();
    };
    let steps = func.head(HEAD);
    let Some(kept) = steps.iter().find_map(|step| match step.op {
        Op::Move { dst, src } if src == out => Some(dst),
        _ => None,
    }) else {
        return Vec::new();
    };
    let Some(path) = steps.iter().find_map(|step| match step.op {
        Op::Offset { reg, base, offset } if reg == out && base == out && offset >= 8 => {
            Some(offset)
        }
        _ => None,
    }) else {
        return Vec::new();
    };
    steps
        .iter()
        .filter_map(|step| match step.op {
            Op::Store {
                value,
                base,
                offset,
                size: 4,
            } if base == kept && ix.isa.is_zero(value) && (4..path).contains(&offset) => {
                usize::try_from(offset).ok()
            }
            _ => None,
        })
        .collect()
}

fn leaf_push(ix: &Index<'_>, steps: &[Step], site: usize, new: usize) -> Option<(usize, usize)> {
    let isa = ix.isa;
    let leaf_arg = isa.arg(1)?;
    let regs = regs_of(ix, steps);
    let at = steps
        .iter()
        .position(|step| step.at == site && step.op == Op::Call(new))?;
    let Val::Stack(leaf) = regs[at][usize::from(isa.sret())] else {
        return None;
    };
    let mut tag = None;
    for (index, step) in steps.iter().enumerate().skip(at + 1).take(PUSH_REACH) {
        let regs = &regs[index];
        let stack = |base: Reg| match regs[usize::from(base)] {
            Val::Stack(sp) => Some(sp),
            _ => None,
        };
        let is_one = |reg: Reg| regs[usize::from(reg)] == Val::Imm(1);
        match step.op {
            Op::Store {
                value,
                base,
                offset,
                size: 4,
            } if flow::imm_of(value, regs) == Some(1) => {
                tag = stack(base).map(|sp| sp + offset);
            }
            Op::StorePair {
                values,
                base,
                offset,
                size: 4,
            } => {
                if let Some(slot) = values.iter().position(|&reg| is_one(reg)) {
                    tag = stack(base).map(|sp| sp + offset + 4 * slot.cast_signed());
                }
            }
            Op::Call(push) if matches!(regs[usize::from(leaf_arg)], Val::Stack(_)) => {
                return Some((push, usize::try_from(tag? - leaf).ok()?));
            }
            _ => {}
        }
    }
    None
}

fn leaf_size(ix: &Index<'_>, push: usize, color: usize, outlined: bool) -> Found<usize> {
    let isa = ix.isa;
    let (Some(first), Some(second)) = (isa.arg(0), isa.arg(1)) else {
        return Err("no argument registers".to_owned());
    };
    let push = ix.func(push)?;
    let callees = if outlined {
        push.flat_steps()
            .iter()
            .filter_map(|step| match step.op {
                Op::Call(callee) => ix.func(callee).ok().map(|callee| callee.flat_steps()),
                _ => None,
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let boxes = push.call(0).ok().map(|callee| callee.steps());
    let mut sizes = [Some(push.steps()), boxes]
        .into_iter()
        .flatten()
        .chain(callees)
        .flat_map(|steps| {
            let regs = regs_of(ix, &steps);
            steps
                .iter()
                .zip(&regs)
                .filter_map(|(step, regs)| {
                    if !matches!(step.op, Op::Call(_)) {
                        return None;
                    }
                    let size = match (regs[usize::from(first)], regs[usize::from(second)]) {
                        (Val::Imm(8), Val::Imm(size)) | (Val::Imm(size), Val::Imm(8)) => size,
                        (Val::Imm(size), _) if aligns_by_8(ix, step) => size,
                        _ => return None,
                    };
                    usize::try_from(size)
                        .ok()
                        .filter(|&size| color + 8 <= size && size <= 0x100)
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    sizes.sort_unstable();
    sizes.dedup();
    match sizes[..] {
        [size] => Ok(size),
        [] => Err("node SVG leaf size not found".to_owned()),
        _ => Err(format!("node SVG leaf sizes {sizes:#x?}")),
    }
}

fn aligns_by_8(ix: &Index<'_>, call: &Step) -> bool {
    const SHORT: usize = 0x40;
    let (Op::Call(callee), Some(first)) = (call.op, ix.isa.arg(0)) else {
        return false;
    };
    let Some(callee) = ix.func(callee).ok().filter(|callee| callee.size() <= SHORT) else {
        return false;
    };
    let steps = callee.steps();
    steps.iter().zip(&regs_of(ix, &steps)).any(|(step, regs)| {
        matches!(step.op, Op::Call(_)) && regs[usize::from(first)] == Val::Imm(8)
    })
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct NodeText {
    pub new: usize,
    pub color: usize,
    pub push: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NameStyle {
    pub typography: usize,
    pub style: u32,
    pub scale: Scale,
    pub line_height: usize,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NameColor {
    pub producers: Vec<usize>,
}

pub fn name_color(ix: &Index<'_>, header: &MessageHeader) -> Found<NameColor> {
    const REACH: usize = 0x100;
    let color = ix.isa.arg(3).ok_or("no fourth argument register")?;
    let mut producers = header
        .sites
        .iter()
        .filter_map(|site| site.producer)
        .collect::<Vec<_>>();
    producers.sort_unstable();
    producers.dedup();
    producers.retain(|&producer| {
        let Ok(func) = ix.func(producer) else {
            return false;
        };
        let flat = func.flat_steps();
        let mut tagged = false;
        flow::follow(
            ix.isa,
            &flat[..flat.len().min(REACH)],
            color,
            |step, holds| {
                if let Op::CmpMem {
                    base,
                    offset: 0,
                    size: 1 | 4,
                    value: 0,
                }
                | Op::Load {
                    base,
                    offset: 0,
                    size: 1 | 4,
                    ..
                } = step.op
                {
                    tagged |= holds(base);
                }
                if let Native::Arm64(Insn::Writeback {
                    rn,
                    imm: 4,
                    load: true,
                    ..
                }) = step.native
                {
                    tagged |= holds(rn);
                }
            },
        );
        tagged
    });
    if producers.is_empty() {
        return Err("no header name producer reads a color tag".into());
    }
    Ok(NameColor { producers })
}

fn builders(header: &MessageHeader) -> Vec<usize> {
    let mut builders = header
        .sites
        .iter()
        .map(|site| site.builder)
        .collect::<Vec<_>>();
    builders.sort_unstable();
    builders.dedup();
    builders
}

fn reads(ix: &Index<'_>, step: &Step) -> u32 {
    use iced_x86::{Decoder, DecoderOptions, InstructionInfoFactory, OpAccess};
    let bit = |reg: Reg| 1_u32 << reg;
    if let Native::X86(_) = step.native {
        let Some(code) = ix.image.read(step.at, usize::from(step.len)) else {
            return u32::MAX;
        };
        let insn = Decoder::with_ip(64, code, step.at as u64, DecoderOptions::NONE).decode();
        let mut factory = InstructionInfoFactory::new();
        return factory
            .info(&insn)
            .used_registers()
            .iter()
            .filter(|used| {
                matches!(
                    used.access(),
                    OpAccess::Read
                        | OpAccess::CondRead
                        | OpAccess::ReadWrite
                        | OpAccess::ReadCondWrite
                )
            })
            .filter_map(|used| {
                let full = used.register().full_register();
                if !full.is_gpr64() {
                    return None;
                }
                Reg::try_from(full.number()).ok().map(bit)
            })
            .fold(0, |mask, reg| mask | reg);
    }
    match step.op {
        Op::Move { src, .. } => bit(src),
        Op::Offset { base, .. }
        | Op::Load { base, .. }
        | Op::LoadPair { base, .. }
        | Op::CmpMem { base, .. }
        | Op::TestMem { base, .. }
        | Op::Atomic { base, .. }
        | Op::VecLoad { base, .. }
        | Op::VecStore { base, .. }
        | Op::VecLoadPair { base, .. }
        | Op::VecStorePair { base, .. }
        | Op::Store {
            value: Value::Imm(_),
            base,
            ..
        } => bit(base),
        Op::Store {
            value: Value::Reg(value),
            base,
            ..
        } => bit(base) | bit(value),
        Op::StorePair {
            values: [first, second],
            base,
            ..
        } => bit(base) | bit(first) | bit(second),
        Op::LoadIndexed { base, index, .. } => bit(base) | bit(index),
        Op::Cmp { reg, .. } => bit(reg),
        Op::Call(_)
        | Op::Jump(_)
        | Op::Branch(_)
        | Op::Addr { .. }
        | Op::Imm { .. }
        | Op::SetCond { .. }
        | Op::Ret => 0,
        Op::Select {
            if_true, if_false, ..
        } => bit(if_true) | bit(if_false),
        Op::Test { lhs, rhs, .. } | Op::Logic { lhs, src: rhs, .. } => match rhs {
            Value::Reg(reg) => bit(lhs) | bit(reg),
            Value::Imm(_) => bit(lhs),
        },
        Op::LogicMem { dst, base, .. } => bit(dst) | bit(base),
        Op::Global { .. } | Op::VecGlobal { .. } | Op::Other => u32::MAX,
    }
}

fn reads_before_call(ix: &Index<'_>, steps: &[Step], reg: Reg) -> bool {
    steps
        .iter()
        .take_while(|step| !flow::calls(step))
        .any(|step| reads(ix, step) & 1 << reg != 0)
}

pub(crate) fn takes_nothing(ix: &Index<'_>, func: usize) -> bool {
    const HEAD: usize = 8;
    let args = (0..4)
        .filter_map(|index| ix.isa.arg(index))
        .fold(0_u32, |mask, reg| mask | 1 << reg);
    let Ok(func) = ix.func(func) else {
        return false;
    };
    for step in func.head(HEAD) {
        if flow::calls(&step) || matches!(step.op, Op::Jump(_) | Op::Ret) {
            return true;
        }
        if reads(ix, &step) & args != 0 {
            return false;
        }
    }
    false
}

fn converts_color(ix: &Index<'_>, func: usize, push_child: usize) -> bool {
    let isa = ix.isa;
    let (Some(first), Some(color)) = (isa.arg(0), isa.arg(1)) else {
        return false;
    };
    let Ok(func) = ix.func(func) else {
        return false;
    };
    let steps = func.flat_steps();
    let mut calls = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        match step.op {
            Op::Call(callee) => calls.push((at, callee)),
            Op::Jump(target) if !(func.start..func.end).contains(&target) => {
                calls.push((at, target));
                break;
            }
            Op::Ret => break,
            _ => {}
        }
    }
    let [(convert, _), (set, callee)] = calls.as_slice() else {
        return false;
    };
    if *callee == push_child {
        return false;
    }
    let into_arg = if isa.sret() == first { color } else { first };
    let regs = regs_of(ix, &steps);
    let into = regs[*convert][usize::from(isa.sret())];
    let handed_code = isa
        .arg(2)
        .is_some_and(|third| matches!(regs[*set][usize::from(third)], Val::Addr(_)));
    carries(isa, &steps, *convert, color, into_arg)
        && matches!(into, Val::Stack(_))
        && regs[*set][usize::from(color)] == into
        && !handed_code
}

fn passed_kind(ix: &Index<'_>, steps: &[Step], push: usize, kind_arg: Reg) -> Option<usize> {
    steps
        .iter()
        .zip(regs_of(ix, steps))
        .find_map(
            |(step, regs)| match (step.op, regs[usize::from(kind_arg)]) {
                (Op::Call(target) | Op::Jump(target), Val::Addr(kind)) if target == push => {
                    Some(kind)
                }
                _ => None,
            },
        )
}

fn child_push<'ix>(ix: &'ix Index<'_>, steps: &[Step]) -> Found<Func<'ix>> {
    let child = ix.isa.arg(1).ok_or("no argument registers")?;
    let push = steps
        .iter()
        .zip(regs_of(ix, steps))
        .find_map(|(step, regs)| match (step.op, regs[usize::from(child)]) {
            (Op::Call(push) | Op::Jump(push), Val::Stack(_)) => Some(push),
            _ => None,
        })
        .ok_or("child_node pushes no child")?;
    ix.func(push)
}

fn pick_push(pushes: &[(usize, usize, bool)], kindless: bool) -> Found<usize> {
    let owns = pushes
        .iter()
        .filter(|&&(_, _, own)| own)
        .map(|&(push, ..)| push)
        .collect::<Vec<_>>();
    let sized = |size: usize| {
        pushes
            .iter()
            .filter(|&&(_, other, _)| other == size)
            .count()
    };
    if owns.is_empty() && pushes.windows(2).all(|pair| pair[0].1 == pair[1].1) {
        pushes
            .first()
            .map(|&(push, ..)| push)
            .ok_or_else(|| "node push_text matched 0 times".to_owned())
    } else if kindless {
        let most = pushes
            .iter()
            .map(|&(_, size, _)| sized(size))
            .max()
            .unwrap_or(0);
        let mut copies = pushes
            .iter()
            .filter(|&&(_, size, _)| most >= 2 && sized(size) == most)
            .map(|&(push, size, _)| (size, push))
            .collect::<Vec<_>>();
        copies.dedup_by_key(|&mut (size, _)| size);
        Ok(one("node push_text", &copies)?.1)
    } else {
        one("node push_text", &owns)
    }
}

pub fn node_text(ix: &Index<'_>, header: &MessageHeader) -> Found<NodeText> {
    const HEAD: usize = 24;
    const CHILD_HEAD: usize = 40;
    let isa = ix.isa;
    let (Some(node), Some(text_arg), Some(kind_arg)) = (isa.arg(0), isa.arg(1), isa.arg(2)) else {
        return Err("no argument registers".to_owned());
    };
    let child_node = ix.func(header.child_node)?;
    let head = |func: &Func<'_>| {
        let mut steps = func.leaf_steps();
        steps.truncate(HEAD);
        steps
    };
    let mut child_head = child_node.leaf_steps();
    child_head.truncate(CHILD_HEAD);
    let push_child = child_push(ix, &child_head)?;
    let kind_of = |steps: &[Step]| passed_kind(ix, steps, push_child.start, kind_arg);
    let child_kind = kind_of(&child_head);
    let pushes = push_child
        .flat_callers()
        .iter()
        .filter_map(|func| {
            let steps = head(func);
            let regs = regs_of(ix, &steps);
            let tags_text = steps.iter().zip(&regs).any(|(step, regs)| {
                let Op::Store {
                    value,
                    base,
                    offset,
                    size: 4,
                } = step.op
                else {
                    return false;
                };
                let at_slot = offset == 0 || child_kind.is_none() && base == isa.sp();
                at_slot
                    && flow::imm_of(value, regs) == Some(1)
                    && matches!(regs[usize::from(base)], Val::Stack(_))
            });
            let kind = kind_of(&steps);
            let (own, copy) = match (kind, child_kind) {
                (Some(kind), Some(child_kind)) => {
                    (kind == child_kind, same_kind(ix, kind, child_kind))
                }
                (None, None) => (false, reads_before_call(ix, &steps, text_arg)),
                _ => (false, false),
            };
            (tags_text && (own || copy)).then_some((func.start, func.end - func.start, own))
        })
        .collect::<Vec<_>>();
    let push = pick_push(&pushes, child_kind.is_none())?;

    let builders = builders(header);
    let ret = isa.ret();
    let mut opens = Vec::<usize>::new();
    let mut colors = Vec::<(usize, usize)>::new();
    for &builder in &builders {
        let steps = ix.func(builder)?.flat_steps();
        for (at, step) in steps.iter().enumerate() {
            let Op::Call(target) = step.op else {
                continue;
            };
            let next = (at + 1..steps.len()).find(|&index| flow::calls(&steps[index]));
            if next.is_some_and(|next| carries(isa, &steps[at + 1..], next - at - 1, ret, node))
                && takes_nothing(ix, target)
            {
                opens.push(target);
            }
            if converts_color(ix, target, push_child.start) {
                colors.push((target, builder));
            }
        }
    }
    let count = |func: usize| opens.iter().filter(|&&open| open == func).count();
    let most = opens.iter().map(|&func| count(func)).max().unwrap_or(0);
    let news = opens
        .iter()
        .copied()
        .filter(|&func| most >= 2 && count(func) == most)
        .collect::<Vec<_>>();
    let new = only(news, "node_new")?;
    colors.sort_unstable();
    colors.dedup();
    let shared = colors
        .iter()
        .map(|&(func, _)| func)
        .filter(|&func| {
            colors.iter().filter(|&&(other, _)| other == func).count() == builders.len()
        })
        .collect::<Vec<_>>();
    let color = only(shared, "node text_color")?;
    Ok(NodeText { new, color, push })
}

fn same_kind(ix: &Index<'_>, first: usize, second: usize) -> bool {
    if !matches!(ix.isa, Isa::Aarch64) {
        return rows::same_code(ix, first, second);
    }
    let calls_of = |start: usize| {
        let steps = ix.func(start).ok()?.flat_steps();
        let end = steps.iter().position(|step| step.op == Op::Ret)?;
        Some(
            steps[..end]
                .iter()
                .filter_map(|step| match step.op {
                    Op::Call(target) => Some(target),
                    _ => None,
                })
                .collect::<Vec<_>>(),
        )
    };
    calls_of(first).is_some_and(|calls| !calls.is_empty() && Some(calls) == calls_of(second))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Scale {
    Call(usize),
    Inline {
        skip_second: usize,
        read: usize,
        first: usize,
        second: usize,
    },
}

pub fn name_style(ix: &Index<'_>, header: &MessageHeader) -> Found<NameStyle> {
    let mut funcs = builders(header);
    for builder in builders(header) {
        funcs.extend(ix.func(builder)?.calls());
    }
    funcs.sort_unstable();
    funcs.dedup();
    let mut styles = funcs
        .into_iter()
        .filter_map(|func| styles_name(ix, func))
        .collect::<Vec<_>>();
    styles.sort_by_key(|style| style.typography);
    styles.dedup();
    one("name style", &styles)
}

fn styles_name(ix: &Index<'_>, func: usize) -> Option<NameStyle> {
    const HEIGHT: usize = 48;
    let steps = ix.func(func).ok()?.steps();
    (0..steps.len()).find_map(|at| {
        let (style, call) = added_style(ix, &steps, at).or_else(|| helper_style(ix, &steps, at))?;
        let Op::Call(typography) = steps[call].op else {
            return None;
        };
        let after = &steps[call + 1..steps.len().min(call + HEIGHT - 1)];
        let (scale, height, rest) = called_scale(ix, after).or_else(|| inlined_scale(ix, after))?;
        let line_height = rest.iter().find_map(|step| match step.op {
            Op::Call(callee) => Some(callee),
            _ => None,
        })?;
        Some(NameStyle {
            typography,
            style,
            scale,
            line_height,
            height,
        })
    })
}

fn added_style(ix: &Index<'_>, steps: &[Step], at: usize) -> Option<(u32, usize)> {
    const PICK: usize = 12;
    let arg1 = ix.isa.arg(1)?;
    let Op::Offset { reg, base, offset } = steps[at].op else {
        return None;
    };
    let style = u32::try_from(offset).ok().filter(|&style| style < 0x100)?;
    if reg != base || reg == ix.isa.sp() {
        return None;
    }
    let window = &steps[at + 1..steps.len().min(at + PICK)];
    let call = window
        .iter()
        .position(|step| matches!(step.op, Op::Call(_)))?;
    window[..call]
        .iter()
        .any(|step| {
            step.op
                == Op::Move {
                    dst: arg1,
                    src: reg,
                }
        })
        .then_some((style, at + 1 + call))
}

fn helper_style(ix: &Index<'_>, steps: &[Step], at: usize) -> Option<(u32, usize)> {
    const SPILL: usize = 3;
    const RELOAD: usize = 40;
    const SHORT: usize = 16;
    let (arg0, arg1, ret) = (ix.isa.arg(0)?, ix.isa.arg(1)?, ix.isa.ret());
    let Op::Call(helper) = steps[at].op else {
        return None;
    };
    let helper = ix
        .func(helper)
        .ok()
        .filter(|helper| helper.size() <= SHORT)?;
    let style = helper.steps().iter().find_map(|step| match step.op {
        Op::Offset { reg, base, offset } if reg == ret && base == arg0 => {
            u32::try_from(offset).ok().filter(|&style| style < 0x100)
        }
        _ => None,
    })?;
    let (spill, slot) = steps[at + 1..steps.len().min(at + 1 + SPILL)]
        .iter()
        .find_map(|step| match step.op {
            Op::Store {
                value: Value::Reg(value),
                base,
                offset,
                size: 4,
            } if value == ret => Some((base, offset)),
            _ => None,
        })?;
    let reloads = &steps[at + 1..steps.len().min(at + RELOAD)];
    let load = reloads.iter().position(|step| {
        step.op
            == Op::Load {
                reg: arg1,
                base: spill,
                offset: slot,
                size: 4,
            }
    })?;
    matches!(reloads.get(load + 1)?.op, Op::Call(_)).then_some((style, at + 2 + load))
}

fn height_at(ix: &Index<'_>, target: usize) -> Option<f32> {
    let height = f32::from_le_bytes(ix.image.read(target, 4)?.try_into().ok()?);
    (8.0..=64.0).contains(&height).then_some(height)
}

fn called_scale<'st>(ix: &Index<'_>, after: &'st [Step]) -> Option<(Scale, f32, &'st [Step])> {
    after.windows(2).enumerate().find_map(|(load, pair)| {
        let (
            Op::Global {
                target,
                store: false,
            },
            Op::Call(scale),
        ) = (pair[0].op, pair[1].op)
        else {
            return None;
        };
        Some((
            Scale::Call(scale),
            height_at(ix, target)?,
            &after[load + 2..],
        ))
    })
}

fn inlined_scale<'st>(ix: &Index<'_>, after: &'st [Step]) -> Option<(Scale, f32, &'st [Step])> {
    const NEAR: usize = 8;
    let arg0 = ix.isa.arg(0)?;
    let setting = |steps: &[Step]| {
        steps
            .windows(2)
            .enumerate()
            .find_map(|(at, pair)| match (pair[0].op, pair[1].op) {
                (Op::Addr { reg, target }, Op::Call(read)) if reg == arg0 => {
                    Some((at + 2, target, read))
                }
                _ => None,
            })
    };
    let near = |from: usize| &after[from.min(after.len())..after.len().min(from + NEAR)];
    (0..after.len()).find_map(|at| {
        let (used, first, read) = setting(&after[at..after.len().min(at + 2)])?;
        let skip_second = after[at.saturating_sub(NEAR)..at]
            .iter()
            .rev()
            .find_map(|step| match step.op {
                Op::Call(callee) => Some(callee),
                _ => None,
            })?;
        let rest = at + used;
        let height = near(rest).iter().find_map(|step| match step.op {
            Op::Global {
                target,
                store: false,
            } => height_at(ix, target),
            _ => None,
        })?;
        let (used, second, again) = setting(near(rest))?;
        (again == read).then_some((
            Scale::Inline {
                skip_second,
                read,
                first,
                second,
            },
            height,
            &after[rest + used..],
        ))
    })
}
