mod model;
mod native_script;

#[cfg(test)]
mod tests;

pub use model::*;

/// The number of bytes in a buffer.
pub fn planted_len(bytes: &Vec<u8>) -> usize {
    bytes.len()
}
