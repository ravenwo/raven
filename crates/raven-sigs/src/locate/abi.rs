use crate::{
    Found,
    index::{Index, Op, Reg, Step, Value, flow},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    Ptr,
    Scalar,
}

#[derive(Clone, Copy, Debug)]
pub struct Abi {
    sret: bool,
    args: &'static [Arg],
}

impl Abi {
    #[must_use]
    pub const fn sret(args: &'static [Arg]) -> Self {
        Self { sret: true, args }
    }

    #[must_use]
    pub const fn plain(args: &'static [Arg]) -> Self {
        Self { sret: false, args }
    }

    pub fn check(self, ix: &Index<'_>, name: &str, func: usize) -> Found<()> {
        let steps = ix.func(func)?.flat_steps();
        let shift = usize::from(self.sret && ix.isa.arg(0) == Some(ix.isa.sret()));
        if self.sret && !touched(ix, &steps, ix.isa.sret()) {
            return Err(format!(
                "{name} {func:#x} never writes the return slot Raven passes it"
            ));
        }
        for (index, arg) in self.args.iter().enumerate() {
            if *arg != Arg::Scalar {
                continue;
            }
            let Some(reg) = ix.isa.arg(index + shift) else {
                break;
            };
            if let Some(at) = flow::dereferenced(ix.isa, &steps, reg) {
                return Err(format!(
                    "{name} {func:#x} reads through its argument {index} at {at:#x}, where Raven \
                passes a length"
                ));
            }
        }
        Ok(())
    }
}

fn touched(ix: &Index<'_>, steps: &[Step], entry: Reg) -> bool {
    let mut used = false;
    flow::follow(ix.isa, steps, entry, |step, holds| {
        used |=
            match step.op {
                Op::Move { src, .. } => holds(src),
                Op::Store {
                    value: Value::Reg(value),
                    ..
                } => holds(value),
                Op::StorePair { values, .. } => values.iter().any(|&value| holds(value)),
                Op::Offset { base, .. } => holds(base),
                op => flow::base(op).is_some_and(holds),
            } || ((flow::calls(step) || matches!(step.op, Op::Jump(_)) || flow::jumps_away(step))
                && (0..32).any(holds));
    });
    used
}
