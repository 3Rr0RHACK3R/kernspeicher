//! Native Lua bindings (feature = "lua"), via `mlua`. The pitch: power
//! users get a REPL to poke at a process live, without recompiling a Rust
//! binary for every experiment. Read-only by default on the Lua side too --
//! `proc:writable()` has to be called explicitly to unlock `write_field`.

use crate::map::Map;
use crate::process::{Process, ReadOnly, ReadWrite};
use crate::types::Address;
use crate::value::Value;
use mlua::{Error as LuaError, Lua, UserData, UserDataMethods, Value as LuaValue};

fn to_lua_err(e: crate::error::KernError) -> LuaError {
    LuaError::RuntimeError(e.to_string())
}

fn value_to_lua(v: Value) -> LuaValue {
    match v {
        Value::I8(n) => LuaValue::Integer(n as i64),
        Value::U8(n) => LuaValue::Integer(n as i64),
        Value::I16(n) => LuaValue::Integer(n as i64),
        Value::U16(n) => LuaValue::Integer(n as i64),
        Value::I32(n) => LuaValue::Integer(n as i64),
        Value::U32(n) => LuaValue::Integer(n as i64),
        Value::I64(n) => LuaValue::Integer(n),
        Value::U64(n) => LuaValue::Integer(n as i64),
        Value::F32(n) => LuaValue::Number(n as f64),
        Value::F64(n) => LuaValue::Number(n),
        Value::Bool(b) => LuaValue::Boolean(b),
        Value::Pointer(n) => LuaValue::Integer(n as i64),
        Value::Bytes(_) | Value::Utf8(_) => {
            // Strings/bytes need a Lua context to allocate; handled by the
            // caller via `lua.create_string` where this matters.
            LuaValue::Nil
        }
    }
}

pub struct LuaProcess {
    pid_only: Option<Process<ReadOnly>>,
    writable: Option<Process<ReadWrite>>,
}

pub struct LuaMap(pub Map);

impl UserData for LuaMap {
    fn add_methods<M: UserDataMethods<Self>>(_methods: &mut M) {
        // The map is opaque from Lua's side; it's just handed back into
        // `process:resolve(map, root)` / `:read_field(...)`.
    }
}

impl UserData for LuaProcess {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("pid", |_, this, ()| {
            let pid = this
                .pid_only
                .as_ref()
                .map(|p| p.pid())
                .or_else(|| this.writable.as_ref().map(|p| p.pid()))
                .expect("either pid_only or writable is always Some");
            Ok(pid)
        });

        methods.add_method(
            "resolve",
            |_, this, (map, root): (mlua::AnyUserData, String)| {
                let map = map.borrow::<LuaMap>()?;
                let addr = if let Some(p) = &this.pid_only {
                    p.resolve(&map.0, &root)
                } else {
                    this.writable.as_ref().unwrap().resolve(&map.0, &root)
                }
                .map_err(to_lua_err)?;
                Ok(addr.0)
            },
        );

        methods.add_method(
            "read_field",
            |lua, this, (map, struct_name, field, base): (mlua::AnyUserData, String, String, u64)| {
                let map = map.borrow::<LuaMap>()?;
                let value = if let Some(p) = &this.pid_only {
                    p.read_field(&map.0, &struct_name, &field, Address(base))
                } else {
                    this.writable.as_ref().unwrap().read_field(&map.0, &struct_name, &field, Address(base))
                }
                .map_err(to_lua_err)?;

                Ok(match value {
                    Value::Utf8(s) => LuaValue::String(lua.create_string(&s)?),
                    Value::Bytes(b) => LuaValue::String(lua.create_string(&b)?),
                    other => value_to_lua(other),
                })
            },
        );

        methods.add_method(
            "write_field",
            |_,
             this,
             (map, struct_name, field, base, value): (
                mlua::AnyUserData,
                String,
                String,
                u64,
                i64,
            )| {
                let Some(p) = &this.writable else {
                    return Err(LuaError::RuntimeError(
                        "this process handle is read-only; attach with writable = true".into(),
                    ));
                };
                let map = map.borrow::<LuaMap>()?;
                // Field-type-directed encoding happens inside write_field
                // via the map; Lua just hands over an integer-ish value.
                p.write_field(
                    &map.0,
                    &struct_name,
                    &field,
                    Address(base),
                    Value::I64(value),
                )
                .map_err(to_lua_err)
            },
        );
    }
}

/// Registers `kern.attach(name_or_pid, { writable = true|false })` and
/// `kern.load_map(path)` into a Lua runtime.
pub fn install(lua: &Lua) -> mlua::Result<()> {
    let kern = lua.create_table()?;

    kern.set(
        "attach",
        lua.create_function(|_, (target, opts): (LuaValue, Option<mlua::Table>)| {
            let writable = opts
                .as_ref()
                .and_then(|t| t.get::<bool>("writable").ok())
                .unwrap_or(false);

            let read_only = match &target {
                LuaValue::String(s) => Process::<ReadOnly>::attach_by_name(&s.to_string_lossy()),
                LuaValue::Integer(pid) => Process::<ReadOnly>::attach_by_pid(*pid as u32),
                _ => {
                    return Err(LuaError::RuntimeError(
                        "kern.attach expects a process name (string) or pid (integer)".into(),
                    ))
                }
            }
            .map_err(to_lua_err)?;

            Ok(if writable {
                LuaProcess {
                    pid_only: None,
                    writable: Some(read_only.into_read_write()),
                }
            } else {
                LuaProcess {
                    pid_only: Some(read_only),
                    writable: None,
                }
            })
        })?,
    )?;

    kern.set(
        "load_map",
        lua.create_function(|_, path: String| Ok(LuaMap(Map::load(path).map_err(to_lua_err)?)))?,
    )?;

    lua.globals().set("kern", kern)?;
    Ok(())
}
