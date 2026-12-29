#[cfg(desktop_locators)]
use crate::{
    index::{
        Func, Index, Op, Step,
        flow::{self, Regs, Val},
    },
    locate::{ARG, copies, regs_of, seeded_steps},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VecPush {
    Function { push: usize, size: usize },
    Inline { grow: usize, size: usize },
}

impl VecPush {
    #[must_use]
    pub const fn size(self) -> usize {
        match self {
            Self::Function { size, .. } | Self::Inline { size, .. } => size,
        }
    }

    #[must_use]
    pub const fn callee(self) -> usize {
        match self {
            Self::Function { push, .. } => push,
            Self::Inline { grow, .. } => grow,
        }
    }

    #[cfg(desktop_locators)]
    pub fn decode(ix: &Index<'_>, callee: usize) -> crate::Found<Self> {
        if let Some(size) = grow_one(ix, callee) {
            return Ok(Self::Inline { grow: callee, size });
        }
        let push = ix.func(callee)?;
        let steps = push.flat_steps();
        let size = copies(ix, &steps, &regs_of(ix, &steps))
            .first()
            .map(|copy| copy.len)
            .or_else(|| push.calls().first().and_then(|&grow| grow_one(ix, grow)))
            .ok_or_else(|| format!("Vec push {callee:#x} copies no fixed size"))?;
        Ok(Self::Function { push: callee, size })
    }
}

#[cfg(desktop_locators)]
fn grow_one(ix: &Index<'_>, func: usize) -> Option<usize> {
    const SMALL: usize = 0x80;
    let grow = ix.func(func).ok().filter(|grow| grow.size() <= SMALL)?;
    let raw = ix.isa.arg(0)?;
    let steps = seeded_steps(ix, grow.flat_steps(), &[(raw, 0)]);
    let regs = regs_of(ix, &steps);
    let call = steps.iter().position(flow::calls)?;
    let arg = |index: usize| ix.isa.arg(index).map(|reg| regs[call][usize::from(reg)]);
    let cap = Val::Spilled { slot: ARG, bias: 0 };
    if arg(1)? != cap || arg(2)? != Val::Imm(1) || !matches!(arg(3)?, Val::Imm(1 | 2 | 4 | 8 | 16))
    {
        return None;
    }
    let size = match ix.isa.arg(4) {
        Some(reg) => regs[call][usize::from(reg)],
        None => win64_fifth(&steps[..call], &regs, regs[call][usize::from(ix.isa.sp())])?,
    };
    match size {
        Val::Imm(size) => usize::try_from(size).ok().filter(|&size| size > 0),
        _ => None,
    }
}

#[cfg(desktop_locators)]
fn win64_fifth(steps: &[Step], regs: &[Regs], sp: Val) -> Option<Val> {
    let Val::Stack(sp) = sp else {
        return None;
    };
    steps.iter().zip(regs).rev().find_map(|(step, regs)| {
        let Op::Store {
            value,
            base,
            offset,
            size: 8,
        } = step.op
        else {
            return None;
        };
        let Val::Stack(at) = regs[usize::from(base)] else {
            return None;
        };
        (at + offset == sp + 0x20).then(|| flow::imm_of(value, regs).map_or(Val::Unknown, Val::Imm))
    })
}

#[cfg(desktop_locators)]
#[derive(Clone, Copy, Debug)]
pub struct InlineSite {
    pub load: usize,
    pub step: usize,
    pub vec: isize,
}

#[cfg(desktop_locators)]
pub fn inline_sites(ix: &Index<'_>, func: &Func<'_>, grow: usize) -> Vec<InlineSite> {
    const BEFORE: usize = 8;
    const AFTER: usize = 32;
    let Some(raw) = ix.isa.arg(0) else {
        return Vec::new();
    };
    let steps = seeded_steps(ix, func.flat_steps(), &[]);
    let regs = regs_of(ix, &steps);
    let slot = |at: usize, base| match regs[at][usize::from(base)] {
        Val::Stack(stack) => Some(stack),
        _ => None,
    };
    let loads = |at: usize, field: isize| {
        matches!(steps[at].op, Op::Load { base, offset, size: 8, .. }
         if slot(at, base).is_some_and(|stack| stack + offset == field))
    };
    steps
        .iter()
        .enumerate()
        .filter_map(|(at, step)| {
            let Op::Call(target) = step.op else {
                return None;
            };
            if func.through_outlined(target) != Some(grow) {
                return None;
            }
            let Val::Stack(vec) = regs[at][usize::from(raw)] else {
                return None;
            };
            let len = vec + 16;
            let load = (at.saturating_sub(BEFORE)..at).rfind(|&before| loads(before, len))?;
            let end = (at + AFTER).min(steps.len());
            (at + 1..end).find(|&after| {
                matches!(steps[after].op, Op::Store {
               value: crate::index::Value::Reg(value),
               base,
               offset,
               size: 8,
            } if slot(after, base).is_some_and(|stack| stack + offset == len)
               && regs[after][usize::from(value)] == Val::Spilled { slot: len, bias: 1 })
            })?;
            Some(InlineSite {
                load,
                step: at,
                vec,
            })
        })
        .collect()
}
