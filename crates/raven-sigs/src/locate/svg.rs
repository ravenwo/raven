use crate::{
    Found,
    index::{
        Func, Index, Op, Step, Value,
        flow::{self, Val},
        op,
    },
    locate::abi::{
        Abi,
        Arg::{Ptr, Scalar},
    },
    locate::{kept, passes_on, regs_of, selectable::holders},
    one,
};

const BUNDLED_SVG: &[u8] = b"features_ui/platform-spotify.svg";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SvgBuilders {
    pub new: usize,
    pub path: usize,
    pub into_any: usize,
    pub size: usize,
    pub style_box: usize,
}

pub fn svg_builders(ix: &Index<'_>) -> Found<SvgBuilders> {
    let mut draws = ix
        .text(BUNDLED_SVG)
        .into_iter()
        .flat_map(|anchor| ix.loads_of(anchor..anchor + 1))
        .filter_map(|(site, _)| Some((ix.function(site)?, site)))
        .collect::<Vec<_>>();
    draws.dedup_by_key(|(func, _)| func.start);
    if draws.is_empty() {
        return Err("bundled SVG draw matched 0 times".to_owned());
    }
    let mut found = Vec::new();
    let mut last_err = String::new();
    for (func, load) in draws {
        match builders_in(ix, func, load) {
            Ok(builders) => found.push(builders),
            Err(err) => last_err = err,
        }
    }
    found.dedup();
    match found.as_slice() {
        [] => Err(last_err),
        _ => one("bundled SVG draw's builders", &found),
    }
}

fn builders_in(ix: &Index<'_>, func: crate::index::Func<'_>, load: usize) -> Found<SvgBuilders> {
    const SETTERS: usize = 6;
    const HEAD: usize = 16;
    let isa = ix.isa;
    let (Some(first), Some(second), Some(size_arg)) = (isa.arg(0), isa.arg(1), isa.arg(2)) else {
        return Err("no argument registers".to_owned());
    };
    let steps = func.flat_steps();
    let at = steps
        .iter()
        .position(|step| step.at == load)
        .ok_or("SVG path load not decoded")?;
    let callee = |index: usize| match steps[index].op {
        Op::Call(callee) => Some(callee),
        _ => None,
    };
    let new = (0..at)
        .rev()
        .find_map(callee)
        .ok_or("svg() call not found")?;
    let after = (at..steps.len()).filter_map(callee).collect::<Vec<_>>();
    let path = *after.first().ok_or("Svg::path call not found")?;
    if [new, path]
        .into_iter()
        .any(|builder| ix.outlined(builder, 12).is_some())
    {
        return Err(format!(
            "Svg builders resolved to an outlined stub: {new:#x}, {path:#x}"
        ));
    }
    let style_box = after
        .iter()
        .skip(1)
        .take(SETTERS)
        .find_map(|&setter| {
            ix.func(setter)
                .ok()?
                .flat_steps()
                .iter()
                .take(HEAD)
                .find_map(|step| match step.op {
                    Op::Load {
                        base,
                        offset,
                        size: 8,
                        ..
                    } if (base == first || base == second) && (0x100..0x800).contains(&offset) => {
                        usize::try_from(offset).ok()
                    }
                    _ => None,
                })
        })
        .ok_or("Svg style box not found")?;
    let flat = func.flat_steps();
    let body = flat
        .iter()
        .position(|step| step.op == Op::Ret)
        .map_or(&flat[..], |ret| &flat[..ret]);
    let mut writes_ret = Vec::new();
    flow::follow(isa, body, isa.sret(), |step, holds| {
        if let Op::Call(callee) = step.op
            && holds(isa.sret())
        {
            writes_ret.push(callee);
        }
    });
    let into_any = *writes_ret.last().ok_or("Svg::into_any call not found")?;
    let size = ix
        .func(into_any)?
        .head(HEAD)
        .iter()
        .find_map(|step| match step.op {
            Op::Imm { reg, value } if reg == size_arg => usize::try_from(value).ok(),
            _ => None,
        })
        .filter(|&size| style_box + 8 <= size && size < 0x1000)
        .ok_or("Svg size not found")?;
    Abi::sret(&[Ptr]).check(ix, "Svg::new", new)?;
    Abi::sret(&[Ptr, Ptr, Scalar]).check(ix, "Svg::path", path)?;
    Abi::sret(&[Ptr]).check(ix, "Svg::into_any", into_any)?;
    Ok(SvgBuilders {
        new,
        path,
        into_any,
        size,
        style_box,
    })
}

pub fn asset_load(ix: &Index<'_>) -> Found<usize> {
    asset_load_with(ix, b"/._-").or_else(|why| {
        asset_load_with(ix, b"/._-:").map_err(|colon| format!("{why}; with colons: {colon}"))
    })
}

fn asset_load_with(ix: &Index<'_>, extra: &[u8]) -> Found<usize> {
    let image = ix.image;
    let record = |slot: usize| {
        let ptr = image.read_usize(slot)?;
        let len = image.read_usize(slot + 8)?;
        let index = image.read_usize(slot + 16)?;
        let path = image
            .read(ptr, len)
            .filter(|_| (3..=200).contains(&len) && index < 100_000)?;
        path.iter()
            .all(|byte| byte.is_ascii_alphanumeric() || extra.contains(byte))
            .then_some(())
    };
    let mut slots = ix
        .text(BUNDLED_SVG)
        .into_iter()
        .flat_map(|string| image.pointers_to(string))
        .filter(|&slot| {
            image.read_usize(slot + 8) == Some(BUNDLED_SVG.len()) && record(slot).is_some()
        })
        .collect::<Vec<_>>();
    slots.dedup();
    let mut start = one("bundled SVG record", &slots)?;
    while let Some(previous) = start.checked_sub(24)
        && record(previous).is_some()
    {
        start = previous;
    }
    let descriptors = image
        .pointers_to(start)
        .into_iter()
        .filter(|&descriptor| !ix.loaders(descriptor..descriptor + 1).is_empty())
        .collect::<Vec<_>>();
    let descriptor = one("asset bundle", &descriptors)?;
    let loaders = ix.loaders(descriptor..descriptor + 1).filter(|func| {
        func.steps()
            .iter()
            .any(|step| matches!(step.op, Op::Branch(_)))
    });
    Ok(loaders.one("asset loader")?.start)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SvgLayout {
    pub layout: usize,
    pub style_box: usize,
}

pub fn svg_layout(ix: &Index<'_>, svg: &SvgBuilders) -> Found<SvgLayout> {
    const HEAD: usize = 24;
    const THUNK: usize = 32;
    let this = ix.isa.arg(0).ok_or("no first argument register")?;
    let size = isize::try_from(svg.size).map_err(|err| err.to_string())?;
    let requests = ix
      .heads(HEAD, |head| {
         head.iter().any(|step| {
            matches!(step.op, Op::Store { base, offset, size: 1, .. } if base == this && offset == size)
         })
      })
      .filter(|func| {
         let steps = func.steps();
         let held = holders(ix.isa, &steps, this);
         let regs = regs_of(ix, &steps);
         steps.iter().zip(held).zip(regs).any(|((step, set), regs)| {
            let Op::Store { value, base, offset, .. } = step.op else {
               return false;
            };
            let value = match value {
               Value::Imm(value) => Val::Imm(value),
               Value::Reg(reg) => regs[usize::from(reg)],
            };
            offset == size && set & 1 << base != 0 && value == Val::Imm(1)
         })
      });
    let through = |call: usize| {
        let mut steps = op::decode(ix.image, ix.isa, call, call + THUNK);
        steps.truncate(
            steps
                .iter()
                .position(|step| matches!(step.op, Op::Jump(_)))
                .map_or(0, |at| at + 1),
        );
        match steps.split_last() {
            Some((
                Step {
                    op: Op::Jump(tail), ..
                },
                moves,
            )) if moves.iter().all(|step| {
                matches!(step.op, Op::Move { .. })
                    || matches!(step.op, Op::Load { base, .. } if base == ix.isa.sp())
            }) =>
            {
                *tail
            }
            _ => call,
        }
    };
    let window = ix.source("src/window.rs");

    let mut found = requests
        .iter()
        .flat_map(Func::calls)
        .map(through)
        .filter(|&call| {
            window
                .iter()
                .any(|func| func.start == call && kept(ix, func, 3, HEAD))
        })
        .collect::<Vec<_>>();
    found.sort_unstable();
    found.dedup();
    let layout = one("Svg's layout", &found)?;
    passes_on(ix, &ix.func(layout)?)?;
    Ok(SvgLayout {
        layout,
        style_box: svg.style_box,
    })
}
