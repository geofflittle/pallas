// The imports and helper the generated values reader of pallas PR 21 needs, at any revision of the stack.
#![allow(unused_imports, dead_code)]

use super::*;
use crate::flat_enum::decode_all;
use crate::{BigInt, Nonce, NonceVariant};
use pallas_codec::minicbor;
use pallas_codec::utils::{Bytes, CborWrap, KeepRaw, Nullable};
use pallas_crypto::hash::{Hash, Hasher};
use std::collections::{BTreeMap, BTreeSet};

/// The bytes of one generated value given as hex.
fn generated(hex: &str) -> &'static [u8] {
    Box::leak(hex::decode(hex).unwrap().into_boxed_slice())
}
