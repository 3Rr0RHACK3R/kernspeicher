use clap::{Parser, Subcommand};
use kernspeicher_lib::{Address, FieldType, Map, Process, Value};

#[derive(Parser)]
#[command(
    name = "kernspeicher",
    about = "Kernspeicher: read/write another process's memory via a JSON map"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the base address of a module inside a running process.
    Base {
        #[arg(long)]
        process: String,
        #[arg(long)]
        module: String,
    },
    /// Resolve a named root from a map and print its address.
    Resolve {
        #[arg(long)]
        process: String,
        #[arg(long)]
        map: String,
        #[arg(long)]
        root: String,
    },
    /// Read one struct field at a given base address.
    Read {
        #[arg(long)]
        process: String,
        #[arg(long)]
        map: String,
        #[arg(long)]
        r#struct: String,
        #[arg(long)]
        field: String,
        #[arg(long, value_parser = parse_base)]
        base: u64,
    },
    /// Write one typed struct field at a given base address.
    Write {
        #[arg(long)]
        process: String,
        #[arg(long)]
        map: String,
        #[arg(long)]
        r#struct: String,
        #[arg(long)]
        field: String,
        #[arg(long, value_parser = parse_base)]
        base: u64,
        /// Value to encode according to the field type in the JSON map.
        #[arg(long)]
        value: String,
    },
}

fn parse_base(s: &str) -> Result<u64, String> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        s.parse::<u64>().map_err(|e| e.to_string())
    }
}

fn parse_i64_auto(input: &str) -> Result<i64, String> {
    if let Some(hex) = input
        .strip_prefix("-0x")
        .or_else(|| input.strip_prefix("-0X"))
    {
        let magnitude = u64::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
        if magnitude == (i64::MAX as u64) + 1 {
            return Ok(i64::MIN);
        }
        let magnitude = i64::try_from(magnitude)
            .map_err(|_| format!("signed integer out of range: {input}"))?;
        return Ok(-magnitude);
    }

    if let Some(hex) = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
    {
        let value = u64::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
        return i64::try_from(value).map_err(|_| format!("signed integer out of range: {input}"));
    }

    input.parse::<i64>().map_err(|e| e.to_string())
}

fn parse_u64_auto(input: &str) -> Result<u64, String> {
    if let Some(hex) = input
        .strip_prefix("0x")
        .or_else(|| input.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        input.parse::<u64>().map_err(|e| e.to_string())
    }
}

fn parse_bytes(input: &str) -> Result<Vec<u8>, String> {
    let compact: String = input
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace() && !matches!(*ch, ',' | ':' | '-'))
        .collect();
    let hex = compact
        .strip_prefix("0x")
        .or_else(|| compact.strip_prefix("0X"))
        .unwrap_or(&compact);

    if hex.is_empty() {
        return Err("byte value must contain at least one hexadecimal byte".into());
    }
    if !hex.is_ascii() {
        return Err("byte value must contain only ASCII hexadecimal digits".into());
    }
    if hex.len() % 2 != 0 {
        return Err("byte value must contain an even number of hexadecimal digits".into());
    }

    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

fn parse_value(field_type: FieldType, input: &str) -> anyhow::Result<Value> {
    let invalid = |expected: &str| anyhow::anyhow!("invalid value {input:?}; expected {expected}");

    let value = match field_type {
        FieldType::I8 => Value::I8(
            parse_i64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("i8"))?,
        ),
        FieldType::U8 => Value::U8(
            parse_u64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("u8"))?,
        ),
        FieldType::I16 => Value::I16(
            parse_i64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("i16"))?,
        ),
        FieldType::U16 => Value::U16(
            parse_u64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("u16"))?,
        ),
        FieldType::I32 => Value::I32(
            parse_i64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("i32"))?,
        ),
        FieldType::U32 => Value::U32(
            parse_u64_auto(input)
                .map_err(anyhow::Error::msg)?
                .try_into()
                .map_err(|_| invalid("u32"))?,
        ),
        FieldType::I64 => Value::I64(parse_i64_auto(input).map_err(anyhow::Error::msg)?),
        FieldType::U64 => Value::U64(parse_u64_auto(input).map_err(anyhow::Error::msg)?),
        FieldType::F32 => Value::F32(input.parse::<f32>().map_err(|_| invalid("f32"))?),
        FieldType::F64 => Value::F64(input.parse::<f64>().map_err(|_| invalid("f64"))?),
        FieldType::Bool => match input.to_ascii_lowercase().as_str() {
            "true" | "1" => Value::Bool(true),
            "false" | "0" => Value::Bool(false),
            _ => return Err(invalid("true, false, 1, or 0")),
        },
        FieldType::Bytes => Value::Bytes(parse_bytes(input).map_err(anyhow::Error::msg)?),
        FieldType::Utf8 => Value::Utf8(input.to_owned()),
        FieldType::Pointer => Value::Pointer(parse_u64_auto(input).map_err(anyhow::Error::msg)?),
    };

    Ok(value)
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Base { process, module } => {
            let proc = Process::attach_by_name(&process)?;
            let base = proc.module_base(&module)?;
            println!("{base}");
        }
        Command::Resolve { process, map, root } => {
            let proc = Process::attach_by_name(&process)?;
            let map = Map::load(&map)?;
            let addr = proc.resolve(&map, &root)?;
            println!("{addr}");
        }
        Command::Read {
            process,
            map,
            r#struct,
            field,
            base,
        } => {
            let proc = Process::attach_by_name(&process)?;
            let map = Map::load(&map)?;
            let value = proc.read_field(&map, &r#struct, &field, Address(base))?;
            println!("{value:?}");
        }
        Command::Write {
            process,
            map,
            r#struct,
            field,
            base,
            value,
        } => {
            let map = Map::load(&map)?;
            let field_type = map.get_struct(&r#struct)?.get_field(&field)?.ty;
            let value = parse_value(field_type, &value)?;
            let proc = Process::attach_by_name(&process)?.into_read_write();
            proc.write_field(&map, &r#struct, &field, Address(base), value.clone())?;
            println!(
                "Wrote {value:?} to {}.{field} at {}",
                r#struct,
                Address(base)
            );
            let observed = proc.read_field(&map, &r#struct, &field, Address(base))?;
            println!("Read-back: {observed:?}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_signed_integer_widths_and_hex() {
        assert_eq!(
            parse_value(FieldType::I8, "-128").unwrap(),
            Value::I8(i8::MIN)
        );
        assert_eq!(
            parse_value(FieldType::I8, "0x7f").unwrap(),
            Value::I8(i8::MAX)
        );
        assert_eq!(
            parse_value(FieldType::I16, "-32768").unwrap(),
            Value::I16(i16::MIN)
        );
        assert_eq!(
            parse_value(FieldType::I32, "1337").unwrap(),
            Value::I32(1337)
        );
        assert_eq!(
            parse_value(FieldType::I32, "-0x10").unwrap(),
            Value::I32(-16)
        );
        assert_eq!(
            parse_value(FieldType::I64, "-9223372036854775808").unwrap(),
            Value::I64(i64::MIN)
        );
        assert_eq!(
            parse_value(FieldType::I64, "0x7fffffffffffffff").unwrap(),
            Value::I64(i64::MAX)
        );
    }

    #[test]
    fn parses_unsigned_integer_widths_and_pointer_hex() {
        assert_eq!(
            parse_value(FieldType::U8, "255").unwrap(),
            Value::U8(u8::MAX)
        );
        assert_eq!(
            parse_value(FieldType::U16, "0xffff").unwrap(),
            Value::U16(u16::MAX)
        );
        assert_eq!(
            parse_value(FieldType::U32, "0x539").unwrap(),
            Value::U32(1337)
        );
        assert_eq!(
            parse_value(FieldType::U64, "18446744073709551615").unwrap(),
            Value::U64(u64::MAX)
        );
        assert_eq!(
            parse_value(FieldType::Pointer, "0x7FF7521A3010").unwrap(),
            Value::Pointer(0x7FF7521A3010)
        );
    }

    #[test]
    fn rejects_signed_and_unsigned_overflow() {
        assert!(parse_value(FieldType::I8, "128").is_err());
        assert!(parse_value(FieldType::I8, "-129").is_err());
        assert!(parse_value(FieldType::I16, "32768").is_err());
        assert!(parse_value(FieldType::I32, "0x80000000").is_err());
        assert!(parse_value(FieldType::U8, "256").is_err());
        assert!(parse_value(FieldType::U32, "-1").is_err());
        assert!(parse_value(FieldType::U64, "18446744073709551616").is_err());
    }

    #[test]
    fn parses_float_boolean_and_utf8_values() {
        assert_eq!(
            parse_value(FieldType::F32, "1.25").unwrap(),
            Value::F32(1.25)
        );
        assert_eq!(
            parse_value(FieldType::F64, "-2.5").unwrap(),
            Value::F64(-2.5)
        );
        assert_eq!(
            parse_value(FieldType::Bool, "true").unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            parse_value(FieldType::Bool, "FALSE").unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            parse_value(FieldType::Bool, "1").unwrap(),
            Value::Bool(true)
        );
        assert_eq!(
            parse_value(FieldType::Bool, "0").unwrap(),
            Value::Bool(false)
        );
        assert_eq!(
            parse_value(FieldType::Utf8, "hello world  ").unwrap(),
            Value::Utf8("hello world  ".into())
        );
        assert!(parse_value(FieldType::F32, "not-a-number").is_err());
        assert!(parse_value(FieldType::Bool, "yes").is_err());
    }

    #[test]
    fn parses_byte_values_with_common_separators() {
        let expected = Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(
            parse_value(FieldType::Bytes, "DE AD BE EF").unwrap(),
            expected
        );
        assert_eq!(
            parse_value(FieldType::Bytes, "0xDEADBEEF").unwrap(),
            expected
        );
        assert_eq!(
            parse_value(FieldType::Bytes, "DE-AD:BE,EF").unwrap(),
            expected
        );
    }

    #[test]
    fn rejects_malformed_byte_values() {
        assert!(parse_value(FieldType::Bytes, "").is_err());
        assert!(parse_value(FieldType::Bytes, "ABC").is_err());
        assert!(parse_value(FieldType::Bytes, "GG").is_err());
        assert!(parse_value(FieldType::Bytes, "DE AD ZZ EF").is_err());
    }

    #[test]
    fn parses_hexadecimal_or_decimal_base_values() {
        assert_eq!(parse_base("0x7FF").unwrap(), 0x7FF);
        assert_eq!(parse_base("0X7FF").unwrap(), 0x7FF);
        assert_eq!(parse_base("140696449441952").unwrap(), 140696449441952);
        assert!(parse_base("not-a-number").is_err());
    }

    #[test]
    fn clap_accepts_the_write_command_arguments() {
        let cli = Cli::try_parse_from([
            "kernspeicher",
            "write",
            "--process",
            "fixture.exe",
            "--map",
            "examples/example.json",
            "--struct",
            "Player",
            "--field",
            "health",
            "--base",
            "0x1000",
            "--value",
            "9001",
        ])
        .unwrap();

        assert!(matches!(
            cli.command,
            Command::Write {
                process,
                r#struct,
                field,
                base: 0x1000,
                value,
                ..
            } if process == "fixture.exe"
                && r#struct == "Player"
                && field == "health"
                && value == "9001"
        ));
    }
}
