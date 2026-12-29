use raven_hook::arm64::Insn;

use crate::{
    Found,
    index::{
        Func, Index, Isa, Native, Op, Reg, Step, Value,
        flow::{Regs, Val},
    },
    locate::{ARG, CodePatch, arg_offset, arm64_b, regs_of, seeded_steps},
};

const TOAST: &[u8] = b"Message forwarded!";
const STUB: usize = 6;
const MOST: usize = 0x80;
const INLINED: usize = 32;

pub fn stay_after_forward(ix: &Index<'_>) -> Found<CodePatch> {
    let dialog = ix.isa.arg(0).ok_or("no first argument register")?;
    let loaders = ix.literal(TOAST);
    let mut dialogs = loaders.iter().copied().collect::<Vec<_>>();
    dialogs.extend(loaders.callers().iter().copied());
    let mut switches = dialogs
        .iter()
        .flat_map(Func::calls)
        .map(|target| {
            ix.outlined(target, STUB)
                .and_then(|stub| match stub.last()?.op {
                    Op::Jump(to) => Some(to),
                    _ => None,
                })
                .unwrap_or(target)
        })
        .filter(|&target| opens_channel(ix, target, dialog))
        .collect::<Vec<_>>();
    switches.sort_unstable();
    switches.dedup();
    if switches.is_empty() {
        return inlined_switch(ix, &dialogs, dialog);
    }
    let switch = crate::one("forward channel switch", &switches)?;
    match ix.isa {
        #[cfg(desktop_locators)]
        Isa::X86_64 { .. } => CodePatch::at(ix, switch, &[0xC3]),
        Isa::Aarch64 => CodePatch::at(ix, switch, &0xD65F_03C0_u32.to_le_bytes()),
        Isa::Thumb2 => Err("Desktop Phoenix has no Thumb-2 build".into()),
    }
}

fn inlined_switch(ix: &Index<'_>, dialogs: &[Func<'_>], dialog: Reg) -> Found<CodePatch> {
    let mut skips = Vec::new();
    for func in dialogs {
        let steps = seeded_steps(ix, func.flat_steps(), &[(dialog, 0)]);
        let steps = reloaded(ix, steps);
        let regs = regs_of(ix, &steps);
        let (frames, homes) = frame_and_homes(ix, &steps, &regs);
        let origin_of = |at: usize, base: Reg| match regs[at][usize::from(base)] {
            value @ Val::Stack(_) if arg_offset(value).is_some() => {
                arg_offset(value).map(Origin::Dialog)
            }
            _ => frames.contains(&base).then_some(Origin::Frame(base)),
        };
        for at in 0..steps.len() {
            let tested = match steps[at].op {
                Op::CmpMem {
                    base,
                    offset,
                    size: 8,
                    value: 1,
                } => origin_of(at, base).map(|origin| (origin, offset, at + 1)),
                Op::Load {
                    reg,
                    base,
                    offset,
                    size: 8,
                } => {
                    let compare = (at + 1..steps.len().min(at + 3))
                        .take_while(|&next| {
                            next == at + 1 || steps[next - 1].writes & 1 << reg == 0
                        })
                        .find(|&next| steps[next].op == Op::Cmp { reg, value: 1 });
                    compare.and_then(|compare| {
                        origin_of(at, base).map(|origin| (origin, offset, compare + 1))
                    })
                }
                _ => None,
            };
            let Some((origin, len, branch)) = tested else {
                continue;
            };
            let Some(&Step {
                op: Op::Branch(target),
                ..
            }) = steps.get(branch)
            else {
                continue;
            };
            let mut after = branch + 1..steps.len().min(branch + 1 + INLINED);
            let reads_ptr = after.clone().any(|at| {
                matches!(
                   steps[at].op,
                   Op::Load { base, offset, size: 8, .. }
                      if offset == len - 8 && origin_of(at, base) == Some(origin)
                )
            });
            let offsets_dialog = after.any(|at| {
                let Op::Offset { base, offset, .. } = steps[at].op else {
                    return false;
                };
                match origin {
                    Origin::Dialog(_) => offset > 0 && origin_of(at, base) == Some(origin),
                    Origin::Frame(_) => offset > 0 && homes.contains(&base),
                }
            });
            if reads_ptr && offsets_dialog {
                let in_frame = matches!(origin, Origin::Frame(_));
                skips.push((
                    in_frame,
                    steps[branch].at,
                    target,
                    steps[branch].native,
                    steps[at],
                ));
            }
        }
    }
    if skips.iter().any(|&(framed, ..)| !framed) {
        skips.retain(|&(framed, ..)| !framed);
    }
    skips.sort_unstable_by_key(|&(_, site, ..)| site);
    skips.dedup_by_key(|&mut (_, site, ..)| site);
    let [(_, site, target, native, test)] = skips[..] else {
        return Err(format!(
            "forward channel switch matched 0 times, {} inlined",
            skips.len()
        ));
    };
    skip_patch(ix, site, target, native, test)
}

fn skip_patch(
    ix: &Index<'_>,
    site: usize,
    target: usize,
    native: Native,
    test: Step,
) -> Found<CodePatch> {
    if let Native::Arm64(insn) = native {
        return match insn {
            Insn::BCond { cond: 1, .. } => {
                CodePatch::at(ix, site, &arm64_b(site, target)?.to_le_bytes())
            }
            _ => Err(format!(
                "the inlined forward switch branch at {site:#x} is no b.ne"
            )),
        };
    }
    match ix.image.read(site, 2) {
        Some([0x75, _]) => CodePatch::at(ix, site, &[0xEB]),
        Some([0x0F, 0x85]) if site % 8 != 7 => CodePatch::at(ix, site, &[0x90, 0xE9]),
        Some([0x0F, 0x85])
            if matches!(test.op, Op::CmpMem { .. })
                && test.at + usize::from(test.len) == site
                && ix
                    .image
                    .read(test.at, usize::from(test.len))
                    .is_some_and(|cmp| {
                        cmp.get(..2).is_some_and(|head| head.contains(&0x83))
                            && cmp.last() == Some(&1)
                    }) =>
        {
            CodePatch::at(ix, site - 1, &[0x80])
        }
        _ => Err(format!(
            "the inlined forward switch branch at {site:#x} is no patchable jne"
        )),
    }
}

fn frame_and_homes(ix: &Index<'_>, steps: &[Step], regs: &[Regs]) -> (Vec<Reg>, Vec<Reg>) {
    let sp = ix.isa.sp();
    let frames = steps
        .iter()
        .filter_map(|step| match step.op {
            Op::Offset {
                reg,
                base,
                offset: 0,
            }
            | Op::Move {
                dst: reg,
                src: base,
            } if base == sp => Some(reg),
            _ => None,
        })
        .chain([sp])
        .collect::<Vec<_>>();
    let homes = steps
        .iter()
        .zip(regs)
        .filter_map(|(step, held)| match step.op {
            Op::Move { dst, src } if arg_offset(held[usize::from(src)]) == Some(0) => Some(dst),
            _ => None,
        })
        .collect::<Vec<_>>();
    (frames, homes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Dialog(isize),
    Frame(Reg),
}

fn reloaded(ix: &Index<'_>, mut steps: Vec<Step>) -> Vec<Step> {
    let sp = ix.isa.sp();
    let regs = regs_of(ix, &steps);
    let slot = |at: usize, base: Reg, offset: isize| match regs[at][usize::from(base)] {
        Val::Stack(frame) if arg_offset(Val::Stack(frame)).is_none() => Some(frame + offset),
        _ => None,
    };
    let mut stored = Vec::<(isize, Option<isize>)>::new();
    for at in 0..steps.len() {
        match steps[at].op {
            Op::Store {
                value: Value::Reg(value),
                base,
                offset,
                size: 8,
            } => {
                if let Some(slot) = slot(at, base, offset) {
                    stored.push((slot, arg_offset(regs[at][usize::from(value)])));
                }
            }
            Op::Store { base, offset, .. } => {
                if let Some(slot) = slot(at, base, offset) {
                    stored.push((slot, None));
                }
            }
            Op::StorePair {
                base, offset, size, ..
            } => {
                if let Some(slot) = slot(at, base, offset) {
                    stored.push((slot, None));
                    stored.push((slot + isize::from(size), None));
                }
            }
            Op::Load {
                reg,
                base,
                offset,
                size: 8,
            } => {
                let held = slot(at, base, offset).and_then(|slot| {
                    stored
                        .iter()
                        .rfind(|&&(stored, _)| stored == slot)
                        .and_then(|&(_, held)| held)
                });
                if let (Some(held), Val::Stack(now)) = (held, regs[at][usize::from(sp)]) {
                    steps[at].op = Op::Offset {
                        reg,
                        base: sp,
                        offset: ARG + held - now,
                    };
                }
            }
            _ => {}
        }
    }
    steps
}

fn opens_channel(ix: &Index<'_>, start: usize, dialog: Reg) -> bool {
    let Some(func) = ix.function(start) else {
        return false;
    };
    if func.start != start || func.end - start > MOST {
        return false;
    }
    let steps = func.steps();
    let len = steps
        .windows(2)
        .find_map(|pair| match (pair[0].op, pair[1].op) {
            (
                Op::CmpMem {
                    base,
                    offset,
                    size: 8,
                    value: 1,
                },
                _,
            ) if base == dialog => Some(offset),
            (
                Op::Load {
                    reg,
                    base,
                    offset,
                    size: 8,
                },
                Op::Cmp {
                    reg: tested,
                    value: 1,
                },
            ) if base == dialog && reg == tested => Some(offset),
            _ => None,
        });
    let Some(len) = len else {
        return false;
    };
    let reads_ptr = steps.iter().any(|step| {
      matches!(step.op, Op::Load { base, offset, size: 8, .. } if base == dialog && offset == len - 8)
   });
    let offsets_dialog = steps.iter().any(|step| {
      matches!(step.op, Op::Offset { reg, base, offset } if reg == dialog && base == dialog && offset > 0)
   });
    reads_ptr && offsets_dialog
}
