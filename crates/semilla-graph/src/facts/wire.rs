//! The binary form of a protobuf message.

use anyhow::{Context, Result, bail};

/// The value of one field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value<'a> {
    Number(u64),
    /// A text, an inner message, or a list of numbers.
    Bytes(&'a [u8]),
    /// A number with a fixed size. No field of the index has this form.
    Fixed,
}

impl<'a> Value<'a> {
    pub(super) fn bytes(self) -> Result<&'a [u8]> {
        match self {
            Value::Bytes(bytes) => Ok(bytes),
            Value::Number(_) | Value::Fixed => bail!("a field with a text or a message has a number"),
        }
    }

    pub(super) fn text(self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).context("a text is not UTF-8")
    }

    pub(super) fn number(self) -> Result<u64> {
        match self {
            Value::Number(number) => Ok(number),
            Value::Bytes(_) | Value::Fixed => bail!("a field with a number has a different form"),
        }
    }
}

/// The rest of a message. As an iterator, it gives the number and the value of each field.
pub(super) struct Fields<'a>(pub(super) &'a [u8]);

impl<'a> Fields<'a> {
    /// Takes the next `size` bytes.
    fn take(&mut self, size: u64) -> Result<&'a [u8]> {
        let (taken, rest) = usize::try_from(size)
            .ok()
            .and_then(|size| self.0.split_at_checked(size))
            .context("a message ends in a field")?;
        self.0 = rest;
        Ok(taken)
    }

    /// Takes a number of seven bits in each byte. The last byte has no high bit.
    fn varint(&mut self) -> Result<u64> {
        let size = self.0.iter().position(|byte| byte & 0x80 == 0).context("a message ends in a number")? + 1;
        let (number, rest) = self.0.split_at(size);
        self.0 = rest;
        number.iter().rev().try_fold(0u64, |value, byte| {
            let high = value.checked_mul(128).context("a number has more than 64 bits")?;
            Ok(high | u64::from(byte & 0x7f))
        })
    }

    fn field(&mut self) -> Result<(u64, Value<'a>)> {
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Number(self.varint()?),
            1 => self.take(8).map(|_| Value::Fixed)?,
            2 => {
                let size = self.varint()?;
                Value::Bytes(self.take(size)?)
            }
            5 => self.take(4).map(|_| Value::Fixed)?,
            form => bail!("a field has the form {form}"),
        };
        Ok((key >> 3, value))
    }

    /// The numbers of a list.
    pub(super) fn numbers(mut self) -> Result<Vec<u32>> {
        let next = || (!self.0.is_empty()).then(|| self.varint().and_then(|number| Ok(u32::try_from(number)?)));
        std::iter::from_fn(next).collect()
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u64, Value<'a>)>;

    fn next(&mut self) -> Option<Self::Item> {
        (!self.0.is_empty()).then(|| self.field())
    }
}
