use crate::{
    Found,
    index::{Index, Isa, Op, Reg, Step, Value, flow},
    locate::abi::{Abi, Arg},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Anchor {
    Stack,
    Host,
}

impl Anchor {
    #[must_use]
    pub const fn id(self) -> &'static [u8] {
        match self {
            Self::Stack => b"user-panels",
            Self::Host => b"user-panels-host",
        }
    }
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct UserPanel {
    pub render: usize,
    pub args: usize,
    pub anchor: Anchor,
    pub wrap: usize,
    pub wrapper: usize,
}

pub fn user_panels(ix: &Index<'_>) -> Found<UserPanel> {
    let (render, anchor) = match ix.literal(Anchor::Host.id()).one("user panel host") {
        Ok(render) => (render, Anchor::Host),
        Err(_) => (
            ix.literal(Anchor::Stack.id()).one("user panel render")?,
            Anchor::Stack,
        ),
    };
    let callers = render.callers();
    let count = callers.iter().count();
    if count != 1 {
        return Err(format!(
            "user panel render {render:?} has {count} callers, not 1"
        ));
    }
    let steps = render.flat_steps();
    let last = last_call(ix.isa, &steps, DivFrom::Setup)
        .map(|found| (found, false))
        .or_else(|err| {
            last_call(ix.isa, &steps, DivFrom::Earlier)
                .map(|found| (found, true))
                .map_err(|_| err)
        })
        .map_err(|err| format!("user panel render {render:?}: {err}"))?;
    let ((wrap, target), returned) = last;
    let wrapper = render
        .through_outlined(target)
        .ok_or_else(|| format!("the wrap call at {wrap:#x} reaches no function"))?;
    if returned && !is_child(ix.isa, &ix.func(wrapper)?.steps()) {
        return Err(format!(
            "user panel render {render:?}: the last call at {wrap:#x} is not Div::child"
        ));
    }
    let args = crate::locate::stack_arity(ix, &render).unwrap_or(match anchor {
        Anchor::Stack => 5,
        Anchor::Host => 7,
    });
    if args > MOST_ARGS {
        return Err(format!(
            "user panel render {render:?} takes {args} arguments"
        ));
    }
    Ok(UserPanel {
        render: render.start,
        args,
        anchor,
        wrap,
        wrapper,
    })
}

pub const MOST_ARGS: usize = 8;

const CHILDREN: isize = 0x40;

fn is_child(isa: Isa, steps: &[Step]) -> bool {
    let (Some(div), Some(first)) = (isa.slot_arg(0), isa.arg(0)) else {
        return false;
    };
    let Some(call) = steps.iter().position(|step| matches!(step.op, Op::Call(_))) else {
        return false;
    };
    let mut children = false;
    flow::follow(isa, &steps[..call], div, |step, holds| {
        if let Op::Offset { reg, base, offset } = step.op
            && reg == first
        {
            children = offset == CHILDREN && holds(base);
        } else if step.writes & 1 << first != 0 {
            children = false;
        }
    });
    children
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DivFrom {
    Setup,
    Earlier,
}

const RBP: Reg = 5;
const PROLOGUE: usize = 320;
const CALL_LENS: [u8; 2] = [5, 6];
const SETUP: usize = 8;

fn last_call(isa: Isa, steps: &[Step], div: DivFrom) -> Result<(usize, usize), String> {
    let (Some(slot_reg), Some(div_reg), Some(rc_reg)) =
        (isa.slot(), isa.slot_arg(0), isa.slot_arg(1))
    else {
        return Err("no argument registers".to_owned());
    };
    let prologue = &steps[..steps.len().min(PROLOGUE)];
    let sp_copy = prologue.iter().find_map(|step| match step.op {
        Op::Move { dst, src } if src == isa.sp() && isa == Isa::Aarch64 => Some(dst),
        _ => None,
    });
    let mut saves = Vec::new();
    flow::follow(isa, prologue, slot_reg, |step, holds| {
        if let Op::Store {
            value: Value::Reg(reg),
            base,
            offset,
            size: 8,
        } = step.op
            && holds(reg)
            && (base == isa.sp()
                || Some(base) == sp_copy
                || isa == (Isa::X86_64 { win64: true }) && base == RBP)
        {
            saves.push((base, offset));
        }
    });
    let [(frame, slot)] = saves[..] else {
        return Err(format!("{} saves of the return slot, not 1", saves.len()));
    };
    let setup = |at: usize| {
        let from = at.saturating_sub(SETUP);
        let after = steps[from..at]
            .iter()
            .rposition(|step| matches!(step.op, Op::Call(_)))
            .map_or(from, |call| from + call + 1);
        &steps[after..at]
    };
    let last_write = |steps: &[Step], reg: Reg| {
        steps
            .iter()
            .rposition(|step| step.writes & 1 << reg != 0)
            .map(|at| (at, steps[at].op))
    };
    let local = |steps: &[Step], reg: Reg| {
        let mut steps = steps;
        loop {
            match last_write(steps, reg) {
                Some((_, Op::Offset { base, .. })) if base == frame => return true,
                Some((at, Op::Offset { base, .. })) if base == reg => steps = &steps[..at],
                _ => return false,
            }
        }
    };
    let reloads = |before: &[Step], setup: &[Step], reg: Reg| {
        let reload = |reg| Op::Load {
            reg,
            base: frame,
            offset: slot,
            size: 8,
        };
        match last_write(setup, reg).map(|(_, op)| op) {
            Some(op) if op == reload(reg) => true,
            Some(Op::Move { src, .. }) => {
                last_write(before, src).map(|(_, op)| op) == Some(reload(src))
            }
            _ => false,
        }
    };
    let div_local = |before: &[Step], setup: &[Step]| match div {
        DivFrom::Setup => local(setup, div_reg),
        DivFrom::Earlier => match last_write(setup, div_reg) {
            Some((_, Op::Move { src, .. })) => local(before, src),
            _ => false,
        },
    };
    let sites = steps
        .iter()
        .enumerate()
        .filter(|&(at, call)| {
            let setup = setup(at);
            matches!(call.op, Op::Call(_))
                && (isa == Isa::Aarch64 || CALL_LENS.contains(&call.len))
                && reloads(&steps[..at], setup, slot_reg)
                && div_local(&steps[..at], setup)
                && local(setup, rc_reg)
        })
        .filter_map(|(_, call)| match call.op {
            Op::Call(target) => Some((call.at, target)),
            _ => None,
        })
        .collect::<Vec<_>>();
    match sites[..] {
        [site] => Ok(site),
        _ => Err(format!("{} wrap calls, not 1", sites.len())),
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NodeComponent {
    pub node_new: usize,
    pub component: usize,
    pub push: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AccountActions {
    DivId,
    Node {
        pair: usize,
        append: usize,
        child_node: usize,
        component: NodeComponent,
    },
}

const PAIR_APPEND_REACH: usize = 16;

pub fn account_actions(ix: &Index<'_>) -> Found<AccountActions> {
    let panel = user_panels(ix)?;
    let input_pairs = funcs_loading(ix, b"account-input-pair");
    if panel.anchor == Anchor::Stack {
        return Ok(AccountActions::DivId);
    }

    let mutes = funcs_loading(ix, b"user-panel-mute");
    let pair = input_pairs.and(&mutes).one("account input pair builder")?;
    let row = pair.callers().one("account row builder")?;
    let steps = row.flat_steps();
    let calls = steps
        .iter()
        .enumerate()
        .filter_map(|(at, step)| {
            let Op::Call(target) = step.op else {
                return None;
            };
            let resolved = row.through_outlined(target).unwrap_or(target);
            (resolved == pair.start).then_some(at)
        })
        .collect::<Vec<_>>();
    let [first, second] = calls[..] else {
        return Err(format!(
            "account row builder {row:?} calls pair builder {pair:?} {} times, not 2",
            calls.len()
        ));
    };
    let next_call = |after: usize| {
        steps[after + 1..]
            .iter()
            .take(PAIR_APPEND_REACH)
            .find_map(|step| {
                let Op::Call(target) = step.op else {
                    return None;
                };
                let resolved = row.through_outlined(target).unwrap_or(target);
                Some((step.at, step.len, resolved))
            })
    };
    let (append, len, child0) =
        next_call(first).ok_or("no child_node call after account input pair")?;
    let (_, _, child1) = next_call(second).ok_or("no child_node call after account output pair")?;
    if child0 != child1 {
        return Err(format!(
            "account pairs append through different callees ({child0:#x} vs {child1:#x})"
        ));
    }
    if ix.isa != Isa::Aarch64 && !CALL_LENS.contains(&len) {
        return Err(format!(
            "account pair append call at {append:#x} is {len} bytes"
        ));
    }
    let component = node_component(ix)?;
    Ok(AccountActions::Node {
        pair: pair.start,
        append,
        child_node: child0,
        component,
    })
}

fn funcs_loading<'ix>(ix: &'ix Index<'ix>, text: &[u8]) -> crate::index::Funcs<'ix> {
    ix.funcs(
        ix.text(text)
            .into_iter()
            .flat_map(|hit| ix.loads_of(hit..hit + 1))
            .map(|(site, _)| site),
    )
}

fn node_component(ix: &Index<'_>) -> Found<NodeComponent> {
    let hits = ix.text(b"row-ring");
    let ring = funcs_loading(ix, b"row-ring").one("row-ring component builder")?;
    let steps = ring.flat_steps();
    let load_at = steps
        .iter()
        .position(|step| matches!(step.op, Op::Addr { target, .. } if hits.contains(&target)))
        .ok_or_else(|| format!("row-ring builder {ring:?} does not load row-ring"))?;

    let call_at = |step: &Step| match step.op {
        Op::Call(target) => Some(ring.through_outlined(target).unwrap_or(target)),
        _ => None,
    };
    let node_new = steps[..load_at]
        .iter()
        .rev()
        .find_map(call_at)
        .ok_or("no node_new call before row-ring")?;
    if steps[..load_at]
        .iter()
        .filter_map(call_at)
        .filter(|&callee| callee == node_new)
        .count()
        < 2
    {
        return Err(format!(
            "row-ring builder {ring:?} does not reuse node_new {node_new:#x}"
        ));
    }
    let mut after = steps[load_at + 1..].iter().filter_map(call_at);
    let wrapper = after
        .next()
        .ok_or("no component wrapper call after row-ring")?;
    let push = after.next().ok_or("no node push call after row-ring")?;

    let wrapper_func = ix.func(wrapper)?;
    let wrapper_steps = wrapper_func.flat_steps();
    let tail = wrapper_steps.iter().find_map(|step| match step.op {
        Op::Jump(target) if !(wrapper_func.start..wrapper_func.end).contains(&target) => {
            Some(wrapper_func.through_outlined(target).unwrap_or(target))
        }
        _ => None,
    });
    let component = if let Some(target) = tail {
        target
    } else {
        let ret_at = wrapper_steps
            .iter()
            .rposition(|step| step.op == Op::Ret)
            .unwrap_or(wrapper_steps.len());
        wrapper_steps[..ret_at]
            .iter()
            .rev()
            .find_map(|step| {
                let Op::Call(target) = step.op else {
                    return None;
                };
                Some(wrapper_func.through_outlined(target).unwrap_or(target))
            })
            .ok_or_else(|| {
                format!("row-ring wrapper {wrapper:#x} calls no component constructor")
            })?
    };

    if component == wrapper || push == wrapper || node_new == push {
        return Err(format!(
            "row-ring component calls are not distinct (new={node_new:#x}, ctor={component:#x}, \
          push={push:#x})"
        ));
    }
    Abi::sret(&[Arg::Ptr, Arg::Scalar, Arg::Ptr, Arg::Ptr, Arg::Ptr]).check(
        ix,
        "NodeComponent::new",
        component,
    )?;
    Abi::plain(&[Arg::Ptr, Arg::Ptr]).check(ix, "NodeComponent::push", push)?;
    Ok(NodeComponent {
        node_new,
        component,
        push,
    })
}
