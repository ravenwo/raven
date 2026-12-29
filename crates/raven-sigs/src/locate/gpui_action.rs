use std::iter;

use raven_hook::arm64::Insn;

use crate::{
    Found,
    index::{
        Funcs, Index, Native, Op, Reg, Step, Value,
        flow::{self, Val},
        op,
    },
    locate::{arg_offset, seeded_steps, x86_memory},
    only,
};

const LOAD_ACTIONS: &[u8] = b"Action with name `";
const WINDOW_NOT_FOUND: &[u8] = b"window not found";
const MOST_SUBMIT: usize = 0x20;
const SUBMIT_STEPS: usize = 6;
const MOST_BUILDER: usize = 0x200;
const MOST_BUILD: usize = 0x80;
const MOST_STEPS: usize = 0x40;
const MOST_NAME: u64 = 0x100;
const TYPE_ID: isize = 0x18;
const BOXED_CLONE: isize = 0x20;
const MOST_CLOSURE: usize = 0x100;
const WORD: usize = size_of::<u64>();
const APP: isize = 0;
const VTABLE: isize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Actions {
    pub dispatch: usize,
    pub units: Vec<Unit>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Unit {
    pub name: String,
    pub vtable: usize,
}

impl std::fmt::Display for Actions {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "dispatch {:#x}, {} unit actions",
            self.dispatch,
            self.units.len()
        )
    }
}

impl Actions {
    #[must_use]
    pub fn unit(&self, name: &str) -> Option<&Unit> {
        self.units.iter().find(|unit| unit.name == name)
    }
}

pub fn actions(ix: &Index<'_>) -> Found<Actions> {
    let mut fields = None;
    let mut units = Vec::new();
    let slots = node_vtables(ix)?
        .into_iter()
        .flat_map(|vtable| ix.image.pointers_to(vtable));
    for slot in slots {
        let Some(builder) = slot
            .checked_sub(WORD)
            .and_then(|value| ix.image.read_usize(value))
            .and_then(|value| ix.image.read_usize(value))
            .filter(|&builder| ix.image.is_code(builder))
        else {
            continue;
        };
        let Some((at, unit)) = built_unit(ix, builder) else {
            continue;
        };
        if *fields.get_or_insert(at) != at {
            return Err(format!(
                "unit action builders keep name and build at {at:x?} and {fields:x?}"
            ));
        }
        units.push(unit);
    }
    if units.is_empty() {
        return Err("no action builds a unit".to_owned());
    }
    Ok(Actions {
        dispatch: window_dispatch(ix, app_dispatch(ix)?)?,
        units,
    })
}

fn node_vtables(ix: &Index<'_>) -> Found<Vec<usize>> {
    let load = ix
        .literal(LOAD_ACTIONS)
        .one("ActionRegistry::load_actions")?;
    let read = load
        .steps()
        .iter()
        .filter_map(|step| match step.op {
            Op::Global {
                target,
                store: false,
            }
            | Op::Addr { target, .. } => Some(target),
            _ => None,
        })
        .collect::<Vec<_>>();
    let registry = |submit: usize| {
        let steps = op::decode_head(ix.image, ix.isa, submit, submit + MOST_SUBMIT, SUBMIT_STEPS);
        let Some(jump) = steps.iter().position(|step| matches!(step.op, Op::Jump(_))) else {
            return false;
        };
        let head = &steps[..jump];
        let target = head.iter().rev().find_map(|step| match step.op {
            Op::Global { target, .. } | Op::Addr { target, .. } => Some(target),
            _ => None,
        });
        let Some(target) = target else {
            return false;
        };
        !head
            .iter()
            .any(|step| flow::calls(step) || matches!(step.op, Op::Branch(_) | Op::Ret))
            && read.iter().any(|&loaded| {
                loaded == target
                    || ix.image.read_usize(loaded) == Some(target)
                    || ix.image.read_usize(target) == Some(loaded)
            })
    };
    let header = [0, WORD, WORD].map(usize::to_le_bytes).concat();
    let (vtables, submits): (Vec<_>, Vec<_>) = ix
        .image
        .find_data(&header)
        .into_iter()
        .filter(|vtable| vtable % WORD == 0)
        .filter_map(|vtable| {
            let submit = ix.image.read_usize(vtable + 3 * WORD)?;
            (ix.image.is_code(submit) && registry(submit)).then_some((vtable, submit))
        })
        .unzip();
    only(submits, "the action nodes' submit")?;
    Ok(vtables)
}

struct Held {
    known: [Option<u64>; 32],
    slots: u32,
    args: u32,
}

impl Held {
    const fn new(slot: Reg, arg: Reg) -> Self {
        Self {
            known: [None; 32],
            slots: 1 << slot,
            args: 1 << arg,
        }
    }

    fn value(&self, ix: &Index<'_>, value: Value) -> Option<u64> {
        match value {
            Value::Imm(imm) => Some(imm),
            Value::Reg(reg) if ix.isa.zero() == Some(reg) => Some(0),
            Value::Reg(reg) => self.known[usize::from(reg)],
        }
    }

    fn stores(&self, ix: &Index<'_>, step: &Step) -> Vec<(isize, Option<u64>)> {
        match step.op {
            Op::Store {
                value,
                base,
                offset,
                size: 8,
            } if self.slots & 1 << base != 0 => vec![(offset, self.value(ix, value))],
            Op::StorePair {
                values: [first, second],
                base,
                offset,
                size: 8,
            } if self.slots & 1 << base != 0 => {
                vec![
                    (offset, self.value(ix, Value::Reg(first))),
                    (offset + 8, self.value(ix, Value::Reg(second))),
                ]
            }
            _ => Vec::new(),
        }
    }

    fn step(&mut self, ix: &Index<'_>, step: &Step) {
        let set = match step.op {
            Op::Addr { reg, target } => Some((reg, u64::try_from(target).ok())),
            Op::Imm { reg, value } => Some((reg, Some(value))),
            Op::Move { dst, src } => Some((dst, self.known[usize::from(src)])),
            Op::Global {
                target,
                store: false,
            } if step.writes.is_power_of_two() => {
                Reg::try_from(step.writes.trailing_zeros()).ok().map(|reg| {
                    let held = ix
                        .image
                        .read_usize(target)
                        .and_then(|at| u64::try_from(at).ok());
                    (reg, held)
                })
            }
            _ => None,
        };
        let (slots, args) = match step.op {
            Op::Move { dst, src } => {
                let copied =
                    |mask: u32| mask & !(1 << dst) | u32::from(mask & 1 << src != 0) << dst;
                (copied(self.slots), copied(self.args))
            }
            _ => (self.slots & !step.writes, self.args & !step.writes),
        };
        (self.slots, self.args) = (slots, args);
        for (reg, known) in self.known.iter_mut().enumerate() {
            if step.writes & 1 << reg != 0 {
                *known = None;
            }
        }
        if let Some((reg, held)) = set {
            self.known[usize::from(reg)] = held;
        }
    }

    fn call(&mut self, ix: &Index<'_>) {
        let clobbered = ix.isa.caller_saved();
        (self.slots, self.args) = (self.slots & !clobbered, self.args & !clobbered);
        for (reg, known) in self.known.iter_mut().enumerate() {
            if clobbered & 1 << reg != 0 {
                *known = None;
            }
        }
    }
}

fn steps_of(ix: &Index<'_>, start: usize, most: usize) -> Vec<Step> {
    ix.func(start).map_or_else(
        |_| op::decode_head(ix.image, ix.isa, start, start + most, MOST_STEPS),
        |func| func.flat_steps(),
    )
}

fn stored(ix: &Index<'_>, builder: usize) -> Option<Vec<(isize, Option<u64>)>> {
    let (slot, arg) = (ix.isa.slot()?, ix.isa.slot_arg(0)?);
    let mut held = Held::new(slot, arg);
    let mut stores = Vec::new();
    for step in &steps_of(ix, builder, MOST_BUILDER) {
        if matches!(step.op, Op::Ret) {
            return Some(stores);
        }
        if flow::calls(step) || matches!(step.op, Op::Branch(_) | Op::Jump(_)) {
            return None;
        }
        stores.extend(held.stores(ix, step));
        held.step(ix, step);
    }
    None
}

fn built_unit(ix: &Index<'_>, builder: usize) -> Option<((isize, isize), Unit)> {
    let stores = stored(ix, builder)?;
    let at = |offset: isize| {
        stores
            .iter()
            .find(|&&(stored, _)| stored == offset)
            .and_then(|&(_, value)| value)
    };
    let names = stores
        .iter()
        .filter_map(|&(offset, value)| {
            let len = at(offset + 8).filter(|len| (1..=MOST_NAME).contains(len))?;
            let text = ix
                .image
                .read(usize::try_from(value?).ok()?, usize::try_from(len).ok()?)?;
            let name = str::from_utf8(text).ok()?;
            action_name(name).then(|| (offset, name.to_owned()))
        })
        .collect::<Vec<_>>();
    let builds = stores
        .iter()
        .filter_map(|&(offset, value)| {
            let build = usize::try_from(value?).ok()?;
            ix.image
                .is_code(build)
                .then(|| unit_vtable(ix, build))
                .flatten()
                .map(|vtable| (offset, vtable))
        })
        .collect::<Vec<_>>();
    let ([(name_at, name)], [(build_at, vtable)]) = (names.as_slice(), builds.as_slice()) else {
        return None;
    };
    Some((
        (*name_at, *build_at),
        Unit {
            name: name.clone(),
            vtable: *vtable,
        },
    ))
}

fn action_name(name: &str) -> bool {
    name.contains("::")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b':')
}

fn unit_vtable(ix: &Index<'_>, build: usize) -> Option<usize> {
    let (slot, json, first) = (ix.isa.slot()?, ix.isa.slot_arg(0)?, ix.isa.arg(0)?);
    let sp = ix.isa.sp();
    let mut held = Held::new(slot, json);
    let mut stores = Vec::new();
    let mut dropped = false;
    for step in &steps_of(ix, build, MOST_BUILD) {
        let tail =
            matches!(step.op, Op::Jump(target) if !(build..build + MOST_BUILD).contains(&target));
        if flow::calls(step) || tail {
            let direct = matches!(step.op, Op::Call(_) | Op::Jump(_));
            if dropped || !direct || held.args & 1 << first == 0 {
                return None;
            }
            dropped = true;
            if tail {
                break;
            }
            held.call(ix);
            continue;
        }
        let through = held.stores(ix, step);
        let elsewhere = match step.op {
            Op::Ret => break,
            Op::Store { base, .. }
            | Op::StorePair { base, .. }
            | Op::VecStore { base, .. }
            | Op::VecStorePair { base, .. }
            | Op::Load { base, .. }
            | Op::LoadPair { base, .. }
            | Op::VecLoad { base, .. }
            | Op::VecLoadPair { base, .. } => base != sp && through.is_empty(),
            Op::Branch(_)
            | Op::Jump(_)
            | Op::Global { .. }
            | Op::LoadIndexed { .. }
            | Op::LogicMem { .. }
            | Op::Atomic { .. } => true,
            _ => flow::jumps_away(step),
        };
        if elsewhere {
            return None;
        }
        stores.extend(through);
        held.step(ix, step);
        if stores.len() == 2 {
            break;
        }
    }
    let ([(0, Some(1)), (8, Some(vtable))] | [(8, Some(vtable)), (0, Some(1))]) = stores.as_slice()
    else {
        return None;
    };
    let vtable = usize::try_from(*vtable).ok()?;
    (ix.image.read_usize(vtable + WORD) == Some(0)
        && ix.image.read_usize(vtable + 2 * WORD) == Some(1))
    .then_some(vtable)
}

fn app_dispatch(ix: &Index<'_>) -> Found<usize> {
    let (Some(app), Some(vtable)) = (ix.isa.arg(0), ix.isa.arg(2)) else {
        return Err("ISA has no argument registers".to_owned());
    };
    let literal = ix.literal(WINDOW_NOT_FOUND);
    let exact = ix
        .image
        .find_bytes(WINDOW_NOT_FOUND)
        .into_iter()
        .map(|at| ix.loaders(at..at + 1))
        .collect::<Vec<_>>();
    let found = literal
        .iter()
        .chain(exact.iter().flat_map(Funcs::iter))
        .filter(|func| {
            let steps = seeded_steps(ix, func.steps(), &[(app, APP), (vtable, VTABLE)]);
            let (mut type_id, mut raised) = (false, false);
            flow::walk(ix.isa, &steps, |_, step, regs| {
                let of = |base: Reg| arg_offset(regs[usize::from(base)]);
                match step.op {
                    Op::Load {
                        base,
                        offset: TYPE_ID,
                        size: 8,
                        ..
                    } if of(base) == Some(VTABLE) => type_id = true,
                    Op::Store {
                        value,
                        base,
                        size: 1,
                        ..
                    } if of(base) == Some(APP) && flow::imm_of(value, regs) == Some(1) => {
                        raised = true
                    }
                    _ => {}
                }
            });
            type_id && raised
        })
        .map(|func| func.start)
        .collect();
    only(found, "App::dispatch_action")
}

fn window_dispatch(ix: &Index<'_>, app_dispatch: usize) -> Found<usize> {
    let closures = ix
        .func(app_dispatch)?
        .steps()
        .iter()
        .filter_map(|step| match step.op {
            Op::Addr { target, .. } => Some(target),
            _ => None,
        })
        .filter(|&vtable| {
            ix.image
                .read_usize(vtable + WORD)
                .is_some_and(|size| size <= MOST_CLOSURE)
                && ix.image.read_usize(vtable + 2 * WORD) == Some(WORD)
        })
        .flat_map(|vtable| [3, 4].map(|slot| ix.image.read_usize(vtable + slot * WORD)))
        .flatten()
        .filter(|&method| ix.image.is_code(method))
        .collect::<Vec<_>>();
    let callees = closures
        .iter()
        .filter_map(|&method| ix.func(method).ok())
        .flat_map(|method| method.calls())
        .collect::<Vec<_>>();
    let found = iter::once(app_dispatch)
        .chain(closures)
        .chain(callees)
        .flat_map(|func| handed_clones(ix, &steps_of(ix, func, MOST_CLOSURE)))
        .collect();
    only(found, "Window::dispatch_action")
}

fn handed_clones(ix: &Index<'_>, steps: &[Step]) -> Vec<usize> {
    let Some(data) = ix.isa.arg(1) else {
        return Vec::new();
    };
    let mut handed = Vec::new();
    for (at, step) in steps.iter().enumerate() {
        if !flow::calls(step) || matches!(step.op, Op::Call(_)) || !clones(ix, steps, at) {
            continue;
        }
        let mut next = None;
        flow::walk_returned(ix.isa, &steps[at..], |index, step, regs| {
            if let (None, Op::Call(target), 1..) = (next, step.op, index) {
                next = Some((target, regs[usize::from(data)] == Val::Returned(0)));
            }
        });
        if let Some((target, true)) = next {
            handed.push(target);
        }
    }
    handed
}

fn clones(ix: &Index<'_>, steps: &[Step], at: usize) -> bool {
    let target = match steps[at].native {
        Native::Arm64(Insn::Blr { rn }) => rn,
        Native::X86(_) => {
            if x86_memory(ix, &steps[at])
                .is_some_and(|(_, offset, size)| offset == BOXED_CLONE && size == WORD)
            {
                return true;
            }
            ix.isa.ret()
        }
        _ => return false,
    };
    steps[..at]
        .iter()
        .rev()
        .find(|step| step.writes & 1 << target != 0)
        .is_some_and(|step| {
            matches!(step.op, Op::Load {
            reg,
            offset: BOXED_CLONE,
            size: 8,
            ..
         } if reg == target)
        })
}
