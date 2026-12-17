#![cfg(feature = "phase2")]

use pallas_crypto::hash::Hasher;
use pallas_primitives::{
    KeepRaw,
    conway::{NativeScript, ScriptRef},
};
use pallas_validate::phase2::to_plutus_data::ToPlutusData;

#[test]
fn a_reference_native_script_built_in_code_hashes_its_encoding() {
    let script = ScriptRef::NativeScript(KeepRaw::from(NativeScript::InvalidHereafter(0)));
    assert_eq!(
        script.to_plutus_data(),
        Hasher::<224>::hash_tagged(&[0x82, 0x05, 0x00], 0).to_plutus_data()
    );
}
