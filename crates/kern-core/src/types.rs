//! Newtypes so that "a number" can never silently stand in for "an address".
//! Mixing these up is the single most common memory-tool bug, so the type
//! system is made to refuse it at compile time rather than catch it at a crash.

use crate::error::{KernError, Result};
use std::fmt;
use std::ops::Add;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Address(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Offset(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Size(pub usize);

impl Address {
    pub const NULL: Address = Address(0);

    pub fn is_null(self) -> bool {
        self.0 == 0
    }

    pub fn add_offset(self, off: Offset) -> Result<Address> {
        let result = if off.0 >= 0 {
            self.0.checked_add(off.0 as u64)
        } else {
            self.0.checked_sub(off.0.unsigned_abs())
        };
        result.map(Address).ok_or(KernError::AddressOverflow)
    }

    pub fn add_size(self, size: Size) -> Result<Address> {
        self.0
            .checked_add(size.0 as u64)
            .map(Address)
            .ok_or(KernError::AddressOverflow)
    }
}

impl Add<Offset> for Address {
    type Output = Result<Address>;
    fn add(self, rhs: Offset) -> Result<Address> {
        self.add_offset(rhs)
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:X}", self.0)
    }
}

impl fmt::Display for Offset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 >= 0 {
            write!(f, "+0x{:X}", self.0)
        } else {
            write!(f, "-0x{:X}", -self.0)
        }
    }
}
