use crate::{
    Found,
    index::{
        Index, Isa, LITERAL_REACH, Op, Step, Value,
        flow::{Regs, Val, walk},
    },
    locate::{CodePatch, clears},
    one,
};

pub fn composer_buttons(ix: &Index<'_>) -> Found<usize> {
    ix.literal(b"gift-button.wrap")
        .one("composer buttons")
        .map(|func| func.start)
}

pub fn composer_emoji(ix: &Index<'_>, bar: usize) -> Found<Option<usize>> {
    let wrappers = ix.literal(b"emoji-tooltip");
    if wrappers.iter().any(|func| func.start == bar) {
        return Ok(None);
    }
    let labels = ix.funcs(
        ix.text(b"CHAT_INPUT_BUTTON_INSERT_EMOJI")
            .into_iter()
            .flat_map(|hit| ix.loads_of(hit.saturating_sub(LITERAL_REACH)..hit + 1))
            .map(|(site, _)| site),
    );
    wrappers
        .and(&labels)
        .one("composer emoji button")
        .map(|func| Some(func.start))
}

pub fn composer_gift(ix: &Index<'_>) -> Found<CodePatch> {
    const BLOCK: usize = 128;
    const SKIP: usize = 0x20;
    const GAP: usize = 6;
    let ids = ix
        .text(b"gift-button.wrap")
        .into_iter()
        .flat_map(|text| ix.loads_of(text..text + 1))
        .map(|(site, _)| site)
        .collect::<Vec<_>>();
    let id = one("gift button id", &ids)?;
    let func = ix
        .function(id)
        .ok_or("gift button has no function bounds")?;
    let steps = func.steps();
    let mut regs = Vec::<Regs>::with_capacity(steps.len());
    walk(ix.isa, &steps, |_, _, before| regs.push(*before));
    let at = steps
        .iter()
        .position(|step| step.at == id)
        .ok_or("gift button id not decoded")?;
    let stores_one = |index: usize| match steps[index].op {
        Op::Store {
            value: Value::Imm(1),
            size: 8,
            ..
        } => true,
        Op::Store {
            value: Value::Reg(reg),
            size: 8,
            ..
        } => regs[index][usize::from(reg)] == Val::Imm(1),
        _ => false,
    };
    let after = (at..steps.len().min(at + BLOCK).saturating_sub(1))
        .find_map(|index| {
            let next = steps[index + 1..]
                .iter()
                .take(GAP)
                .find(|step| matches!(step.op, Op::Jump(_) | Op::Call(_) | Op::Branch(_)))?;
            match next.op {
                Op::Jump(after) if stores_one(index) => Some(after),
                _ => None,
            }
        })
        .ok_or("gift button stores no Some")?;
    let none = none_store(ix, &steps, &regs, after)?;
    let skips = |target: usize| (none.saturating_sub(SKIP)..=none).contains(&target);
    let first = steps
        .iter()
        .take_while(|step| step.at < none)
        .position(|step| matches!(step.op, Op::Branch(target) if skips(target)))
        .ok_or_else(|| format!("no branch skips the gift button before {none:#x}"))?;
    let Op::Branch(target) = steps[first].op else {
        return Err("the gift button skip is no branch".to_owned());
    };
    let site = steps[first].at;
    if let Isa::X86_64 { .. } = ix.isa {
        let patchable = |at: usize| ix.image.read(at, 2) == Some(&[0x0F, 0x85][..]) && at % 8 != 7;
        let jne = steps[first..]
            .iter()
            .take_while(|step| {
                !matches!(step.op, Op::Branch(to) | Op::Jump(to) if to != target)
                    && !matches!(step.op, Op::Call(_) | Op::Ret)
            })
            .filter(|step| step.op == Op::Branch(target))
            .map(|step| step.at)
            .find(|&at| patchable(at))
            .ok_or_else(|| format!("the gift button branch at {site:#x} is no patchable jne"))?;
        return CodePatch::at(ix, jne, &[0x90, 0xE9]);
    }
    let delta = target.cast_signed() - site.cast_signed();
    if delta % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&delta) {
        return Err(format!("gift button branch at {site:#x} out of B range"));
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked 26-bit signed word offset"
    )]
    let jump = 0x1400_0000 | (((delta >> 2) as u32) & 0x03FF_FFFF);
    CodePatch::at(ix, site, &jump.to_le_bytes())
}

fn none_store(ix: &Index<'_>, steps: &[Step], regs: &[Regs], after: usize) -> Found<usize> {
    const RELOADS: usize = 3;
    let end = steps
        .iter()
        .position(|step| step.at + usize::from(step.len) == after)
        .ok_or_else(|| format!("gift button jumps to {after:#x}, between steps"))?;
    (end.saturating_sub(RELOADS)..=end)
        .rev()
        .take_while(|&index| {
            index == end
                || (index + 1..=end).all(|later| match steps[later].op {
                    Op::Load { .. } | Op::Imm { .. } => true,
                    Op::Store {
                        value: Value::Reg(_),
                        base,
                        ..
                    } => matches!(regs[later][usize::from(base)], Val::Stack(_)),
                    _ => false,
                })
        })
        .find(|&index| {
            let (base, size) = match steps[index].op {
                Op::Store {
                    value, base, size, ..
                } if value == Value::Imm(0) || Some(value) == ix.isa.zero().map(Value::Reg) => {
                    (base, size)
                }
                _ => {
                    let Some((base, _, size)) = clears(ix, &steps[index]) else {
                        return false;
                    };
                    (base, size)
                }
            };
            size == 8 && matches!(regs[index][usize::from(base)], Val::Stack(_))
        })
        .map(|index| steps[index].at)
        .ok_or_else(|| format!("gift button jumps to {after:#x}, after no None store"))
}
