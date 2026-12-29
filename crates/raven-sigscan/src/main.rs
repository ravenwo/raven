use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter, Mnemonic, OpKind};
use object::{Object, ObjectSection, SectionKind};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::Path,
};

const MAX_LITERAL_MATCHES: usize = 24;
const MAX_REFERENCES_PER_LITERAL: usize = 8;

const USAGE: &str = "usage: raven-sigscan <Discord.exe|libapp.so> --check | --check-mobile | --source <suffix> | --literal <text> | --function-rva <hex> | --callers <hex>";

fn main() {
    if let Err(error) = run() {
        eprintln!("raven-sigscan: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let Some(image_path) = args.next() else {
        return Err(USAGE.to_owned());
    };
    let option = args.next();
    let check = match option.as_deref() {
        Some("--check") => Some(raven_sigs::locate::Family::Desktop),
        Some("--check-mobile") => Some(raven_sigs::locate::Family::Mobile),
        _ => None,
    };
    if let Some(family) = check {
        if args.next().is_some() {
            return Err(USAGE.to_owned());
        }
        return check_image(Path::new(&image_path), family);
    }
    let Some(query) = args.next() else {
        return Err(USAGE.to_owned());
    };
    if option.as_deref() == Some("--source") && !query.is_empty() {
        return dump_source(Path::new(&image_path), &query);
    }
    if !matches!(
        option.as_deref(),
        Some("--literal" | "--function-rva" | "--callers")
    ) || query.is_empty()
    {
        return Err(USAGE.to_owned());
    }

    let image_path = Path::new(&image_path);
    let image = fs::read(image_path)
        .map_err(|error| format!("could not read {}: {error}", image_path.display()))?;
    let file = object::File::parse(image.as_slice())
        .map_err(|error| format!("could not parse Phoenix image: {error}"))?;
    if file.architecture() != object::Architecture::X86_64 {
        return Err(format!(
            "expected an x86-64 Phoenix executable, found {:?}",
            file.architecture()
        ));
    }

    let image_base = file.relative_address_base();
    if option.as_deref() == Some("--callers") {
        let rva = parse_hex(&query)?;
        let target = image_base + rva;
        let functions = file
            .section_by_name(".pdata")
            .and_then(|section| section.data().ok())
            .map(|data| parse_runtime_functions(data, image_base))
            .unwrap_or_default();
        let text_sections = file
            .sections()
            .filter(|section| section.kind() == SectionKind::Text)
            .filter_map(|section| {
                let name = section.name().ok()?.to_owned();
                let data = section.data().ok()?;
                Some((name, section.address(), data))
            })
            .collect::<Vec<_>>();
        let callers = find_direct_callers(&text_sections, target);
        println!("Direct callers of RVA {rva:#x}: {}", callers.len());
        for caller in callers.iter().take(64) {
            match containing_function(&functions, *caller) {
                Some((start, end)) => println!(
                    "  call at RVA {:#x}, caller function RVA {:#x}..{:#x}",
                    caller - image_base,
                    start - image_base,
                    end - image_base
                ),
                None => println!(
                    "  call at RVA {:#x}, caller function not found",
                    caller - image_base
                ),
            }
        }
        if callers.len() > 64 {
            println!("  ... {} more callers omitted", callers.len() - 64);
        }
        println!("Read-only analysis only; no process was started or modified.");
        return Ok(());
    }
    if option.as_deref() == Some("--function-rva") {
        let rva = parse_hex(&query)?;
        let functions = file
            .section_by_name(".pdata")
            .and_then(|section| section.data().ok())
            .map(|data| parse_runtime_functions(data, image_base))
            .unwrap_or_default();
        let address = image_base + rva;
        let (start, end) = containing_function(&functions, address)
            .ok_or_else(|| format!("RVA {rva:#x} is not inside a .pdata function range"))?;
        let Some(section) = file
            .sections()
            .find(|section| section.kind() == SectionKind::Text && section.address() <= start)
        else {
            return Err(format!(
                "function at RVA {:#x} is outside code sections",
                start - image_base
            ));
        };
        let section_address = section.address();
        let section_name = section.name().unwrap_or("<code>").to_owned();
        let code = section
            .data()
            .map_err(|error| format!("could not read {section_name}: {error}"))?;
        let start_offset = (start - section_address) as usize;
        let end_offset = (end - section_address) as usize;
        if start_offset >= code.len() || end_offset > code.len() || start_offset >= end_offset {
            return Err("function range exceeds its code section".to_owned());
        }
        println!(
            "{} function RVA {:#x}..{:#x}",
            section_name,
            start - image_base,
            end - image_base
        );
        let mut decoder = Decoder::with_ip(
            64,
            &code[start_offset..end_offset],
            start,
            DecoderOptions::NONE,
        );
        let mut formatter = IntelFormatter::new();
        let mut line = String::new();
        let mut instructions = 0;
        while decoder.can_decode() && instructions < 256 {
            let instruction = decoder.decode();
            line.clear();
            formatter.format(&instruction, &mut line);
            println!("{:#010x}  {line}", instruction.ip() - image_base);
            instructions += 1;
        }
        if decoder.can_decode() {
            println!("... function listing limited to 256 instructions");
        }
        println!("Read-only analysis only; no process was started or modified.");
        return Ok(());
    }

    let text_sections = file
        .sections()
        .filter(|section| section.kind() == SectionKind::Text)
        .filter_map(|section| {
            let name = section.name().ok()?.to_owned();
            let data = section.data().ok()?;
            Some((name, section.address(), data))
        })
        .collect::<Vec<_>>();
    let read_only_sections = file
        .sections()
        .filter(|section| section.kind() != SectionKind::Text)
        .filter_map(|section| {
            let name = section.name().ok()?.to_owned();
            let data = section.data().ok()?;
            Some((name, section.address(), data))
        })
        .collect::<Vec<_>>();
    if text_sections.is_empty() || read_only_sections.is_empty() {
        return Err("Phoenix image has no readable code or data sections".to_owned());
    }

    let functions = file
        .section_by_name(".pdata")
        .and_then(|section| section.data().ok())
        .map(|data| parse_runtime_functions(data, image_base))
        .unwrap_or_default();
    let mut literal_matches = Vec::new();
    for (name, address, data) in &read_only_sections {
        find_bytes(data, query.as_bytes())
            .into_iter()
            .for_each(|offset| {
                literal_matches.push((name.as_str(), address + offset as u64, "UTF-8"));
            });
        let wide = query
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        find_bytes(data, &wide).into_iter().for_each(|offset| {
            literal_matches.push((name.as_str(), address + offset as u64, "UTF-16"));
        });
    }
    if literal_matches.is_empty() {
        return Err(format!(
            "literal {query:?} was not found in read-only sections"
        ));
    }
    let omitted_literals = literal_matches.len().saturating_sub(MAX_LITERAL_MATCHES);
    literal_matches.truncate(MAX_LITERAL_MATCHES);

    println!(
        "Image: {} ({:?}), base {image_base:#x}",
        image_path.display(),
        file.architecture()
    );
    println!(
        "Indexed {} x64 function ranges from .pdata",
        functions.len()
    );
    let targets = literal_matches
        .iter()
        .map(|(_, address, _)| *address)
        .collect::<HashSet<_>>();
    let references = find_code_references(&text_sections, &targets);
    for (section_name, target, encoding) in literal_matches {
        println!(
            "\n{encoding} literal in {section_name} at RVA {:#x}",
            target - image_base
        );
        let references = references
            .get(&target)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if references.is_empty() {
            println!("  No direct RIP-relative code reference found.");
            continue;
        }
        for reference in references.iter().take(MAX_REFERENCES_PER_LITERAL) {
            let function = containing_function(&functions, reference.address);
            match function {
                Some((start, end)) => println!(
                    "  {} ref RVA {:#x}: {}; function RVA {:#x}..{:#x}",
                    reference.section,
                    reference.address - image_base,
                    reference.instruction,
                    start - image_base,
                    end - image_base,
                ),
                None => println!(
                    "  {} ref RVA {:#x}: {}; no .pdata function range",
                    reference.section,
                    reference.address - image_base,
                    reference.instruction,
                ),
            }
        }
        let omitted_references = references.len().saturating_sub(MAX_REFERENCES_PER_LITERAL);
        if omitted_references > 0 {
            println!("  ... {omitted_references} more code references omitted");
        }
    }
    if omitted_literals > 0 {
        println!("\n... {omitted_literals} more literal matches omitted");
    }
    println!("\nRead-only analysis only; no process was started or modified.");
    Ok(())
}

#[derive(Debug)]
struct CodeReference {
    section: String,
    address: u64,
    instruction: String,
}

fn find_code_references(
    sections: &[(String, u64, &[u8])],
    targets: &HashSet<u64>,
) -> HashMap<u64, Vec<CodeReference>> {
    let mut found = HashMap::<u64, Vec<CodeReference>>::new();
    let mut formatter = IntelFormatter::new();
    let mut formatted = String::new();
    for (name, address, code) in sections {
        let mut decoder = Decoder::with_ip(64, code, *address, DecoderOptions::NONE);
        while decoder.can_decode() {
            let instruction = decoder.decode();
            if instruction.is_invalid() || !instruction.is_ip_rel_memory_operand() {
                continue;
            }
            let target = instruction.ip_rel_memory_address();
            if !targets.contains(&target)
                || !(0..instruction.op_count())
                    .any(|operand| instruction.op_kind(operand) == OpKind::Memory)
            {
                continue;
            }
            formatted.clear();
            formatter.format(&instruction, &mut formatted);
            found.entry(target).or_default().push(CodeReference {
                section: name.clone(),
                address: instruction.ip(),
                instruction: formatted.clone(),
            });
        }
    }
    found
}

fn find_direct_callers(sections: &[(String, u64, &[u8])], target: u64) -> Vec<u64> {
    let mut callers = Vec::new();
    for (_, address, code) in sections {
        let mut decoder = Decoder::with_ip(64, code, *address, DecoderOptions::NONE);
        while decoder.can_decode() {
            let instruction = decoder.decode();
            if instruction.mnemonic() == Mnemonic::Call
                && instruction.op_kind(0) == OpKind::NearBranch64
                && instruction.near_branch_target() == target
            {
                callers.push(instruction.ip());
            }
        }
    }
    callers.sort_unstable();
    callers
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Vec<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    haystack
        .windows(needle.len())
        .enumerate()
        .filter_map(|(offset, bytes)| (bytes == needle).then_some(offset))
        .collect()
}

fn parse_hex(value: &str) -> Result<u64, String> {
    u64::from_str_radix(value.trim_start_matches("0x"), 16)
        .map_err(|error| format!("invalid hexadecimal RVA {value:?}: {error}"))
}

fn parse_runtime_functions(data: &[u8], image_base: u64) -> Vec<(u64, u64)> {
    let mut functions = data
        .chunks_exact(12)
        .filter_map(|entry| {
            let start = u32::from_le_bytes(entry[0..4].try_into().ok()?) as u64;
            let end = u32::from_le_bytes(entry[4..8].try_into().ok()?) as u64;
            (start < end).then_some((image_base + start, image_base + end))
        })
        .collect::<Vec<_>>();
    functions.sort_unstable_by_key(|range| range.0);
    functions
}

fn containing_function(functions: &[(u64, u64)], address: u64) -> Option<(u64, u64)> {
    let index = functions.partition_point(|(start, _)| *start <= address);
    index
        .checked_sub(1)
        .and_then(|index| functions.get(index).copied())
        .filter(|(_, end)| address < *end)
}

fn check_image(image_path: &Path, family: raven_sigs::locate::Family) -> Result<(), String> {
    use raven_sigs::{
        file::{BinaryFile, Machine},
        index::{Index, Isa},
        locate::LOCATORS,
    };

    let bytes = fs::read(image_path)
        .map_err(|error| format!("could not read {}: {error}", image_path.display()))?;
    let parsed = BinaryFile::parse(&image_path.display().to_string(), &bytes)
        .map_err(|error| error.to_string())?;
    let image = parsed.image();
    let isa = match parsed.machine() {
        Machine::X86_64 => Isa::X86_64 { win64: true },
        Machine::Aarch64 => Isa::Aarch64,
        Machine::Arm => Isa::Thumb2,
    };
    let ix = Index::new(image, isa);
    let label = match family {
        raven_sigs::locate::Family::Desktop => "desktop",
        raven_sigs::locate::Family::Mobile => "mobile",
    };
    println!("Image: {} ({:?})", image_path.display(), image.format);
    let mut missed = Vec::new();
    for locator in LOCATORS {
        if !locator.families.contains(&family) {
            continue;
        }
        match (locator.run)(&ix) {
            Ok(detail) => println!("  OK   {:28} {}", locator.name, detail),
            Err(err) => {
                println!("  MISS {:28} {}", locator.name, err);
                missed.push(locator.name);
            }
        }
    }
    println!(
        "Summary: {} missed out of {} {label} locators.",
        missed.len(),
        LOCATORS
            .iter()
            .filter(|loc| loc.families.contains(&family))
            .count()
    );
    if !missed.is_empty() {
        return Err(format!("missed locators: {}", missed.join(", ")));
    }
    Ok(())
}

fn dump_source(image_path: &Path, suffix: &str) -> Result<(), String> {
    use raven_sigs::{
        file::{BinaryFile, Machine},
        index::{Index, Isa},
    };
    use std::collections::HashMap;

    let bytes = fs::read(image_path)
        .map_err(|error| format!("could not read {}: {error}", image_path.display()))?;
    let parsed = BinaryFile::parse(&image_path.display().to_string(), &bytes)
        .map_err(|error| error.to_string())?;
    let isa = match parsed.machine() {
        Machine::X86_64 => Isa::X86_64 { win64: true },
        Machine::Aarch64 => Isa::Aarch64,
        Machine::Arm => Isa::Thumb2,
    };
    let ix = Index::new(parsed.image(), isa);
    let funcs = ix.source(suffix);
    println!(
        "source({suffix:?}) matched {} functions",
        funcs.iter().count()
    );
    for func in funcs.iter() {
        let mut counts = HashMap::<usize, usize>::new();
        for (_, callee) in func.calls_at() {
            *counts.entry(callee).or_default() += 1;
        }
        let max_rep = counts.values().copied().max().unwrap_or(0);
        println!(
            "  {:#x}..{:#x} size={:#x} callers={} max_repeat={}",
            func.start,
            func.end,
            func.size(),
            func.callers().len(),
            max_rep
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{containing_function, find_bytes, parse_runtime_functions};

    #[test]
    fn byte_search_returns_all_matches() {
        assert_eq!(find_bytes(b"ravenraven", b"raven"), vec![0, 5]);
        assert!(find_bytes(b"abc", b"longer").is_empty());
    }

    #[test]
    fn runtime_function_ranges_use_image_relative_addresses() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x1000u32.to_le_bytes());
        bytes.extend_from_slice(&0x1100u32.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let functions = parse_runtime_functions(&bytes, 0x1400_0000_0);
        assert_eq!(functions, vec![(0x1400_01000, 0x1400_01100)]);
        assert_eq!(
            containing_function(&functions, 0x1400_01050),
            Some((0x1400_01000, 0x1400_01100))
        );
        assert_eq!(containing_function(&functions, 0x1400_01100), None);
    }
}
