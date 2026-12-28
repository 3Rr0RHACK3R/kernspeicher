//! Exercise the real OS memory-write API against a buffer owned by this
//! test process. This runs on Linux and Windows (including under Wine) and
//! avoids modifying any unrelated process.

use kernspeicher_lib::{Address, Map, Process, Value};

fn test_map() -> Map {
    serde_json::from_str(
        r#"
        {
            "target": { "module": "self-test" },
            "structs": {
                "Player": {
                    "fields": {
                        "health": { "offset": "0x0", "type": "i32" },
                        "ammo": { "offset": "0x4", "type": "i32", "xor": "0x5A5A5A5A" },
                        "name": { "offset": "0x8", "type": "utf8", "len": 16 },
                        "tag": { "offset": "0x18", "type": "bytes", "len": 4 },
                        "alive": { "offset": "0x1C", "type": "bool" }
                    }
                }
            },
            "roots": {}
        }
        "#,
    )
    .expect("parse test map")
}

#[test]
fn writes_and_reads_typed_fields_in_own_process_memory() {
    // Box keeps the allocation at a stable address while the OS APIs access it.
    let mut region = Box::new([0u8; 64]);
    let base = Address(region.as_mut_ptr() as usize as u64);
    let map = test_map();
    let process = Process::attach_by_pid(std::process::id())
        .expect("attach to current process")
        .into_read_write();

    process
        .write_field(&map, "Player", "health", base, Value::I32(9001))
        .expect("write i32 field");
    assert_eq!(
        process.read_field(&map, "Player", "health", base).unwrap(),
        Value::I32(9001)
    );

    process
        .write_field(&map, "Player", "ammo", base, Value::I32(1234))
        .expect("write XOR-encoded i32 field");
    assert_eq!(
        process.read_field(&map, "Player", "ammo", base).unwrap(),
        Value::I32(1234)
    );
    let xor_mask = 0x5A5A5A5Au32.to_le_bytes();
    let encoded = 1234i32
        .to_le_bytes()
        .iter()
        .zip(xor_mask)
        .map(|(byte, mask)| *byte ^ mask)
        .collect::<Vec<_>>();
    assert_eq!(&region[4..8], encoded.as_slice());

    process
        .write_field(
            &map,
            "Player",
            "name",
            base,
            Value::Utf8("Kernspeicher".into()),
        )
        .expect("write nul-padded UTF-8 field");
    assert_eq!(
        process.read_field(&map, "Player", "name", base).unwrap(),
        Value::Utf8("Kernspeicher".into())
    );
    assert_eq!(region[8 + "Kernspeicher".len()], 0);

    process
        .write_field(
            &map,
            "Player",
            "tag",
            base,
            Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF]),
        )
        .expect("write fixed-width bytes");
    assert_eq!(
        process.read_field(&map, "Player", "tag", base).unwrap(),
        Value::Bytes(vec![0xDE, 0xAD, 0xBE, 0xEF])
    );

    process
        .write_field(&map, "Player", "alive", base, Value::Bool(true))
        .expect("write bool field");
    assert_eq!(
        process.read_field(&map, "Player", "alive", base).unwrap(),
        Value::Bool(true)
    );
}

#[test]
fn rejects_type_and_width_mismatches_without_changing_memory() {
    let mut region = Box::new([0u8; 64]);
    let base = Address(region.as_mut_ptr() as usize as u64);
    let map = test_map();
    let process = Process::attach_by_pid(std::process::id())
        .expect("attach to current process")
        .into_read_write();

    process
        .write_field(&map, "Player", "health", base, Value::I32(77))
        .expect("seed initial health");

    assert!(process
        .write_field(&map, "Player", "health", base, Value::U32(88))
        .is_err());
    assert!(process
        .write_field(&map, "Player", "tag", base, Value::Bytes(vec![1, 2, 3]))
        .is_err());
    assert!(process
        .write_field(
            &map,
            "Player",
            "name",
            base,
            Value::Utf8("this string is too long".into())
        )
        .is_err());

    assert_eq!(
        process.read_field(&map, "Player", "health", base).unwrap(),
        Value::I32(77),
        "failed writes must not alter the previously written field"
    );
    assert_eq!(&region[0..4], &77i32.to_le_bytes());
}
