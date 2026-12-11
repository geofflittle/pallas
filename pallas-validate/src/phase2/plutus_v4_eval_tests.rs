//! Scripts applied to the arguments the Haskell ledger applied, against its units and verdicts.
use super::{evaluator::ScriptEvalResult, native_evaluator::eval_native};
use pallas_codec::minicbor;
use pallas_primitives::dijkstra::{ExUnits, Language, PlutusData};
use serde_json::Value;

fn cases(json: &str) -> Vec<Value> {
    serde_json::from_str(json).unwrap()
}

fn fixture() -> Vec<Value> {
    cases(include_str!("../../../test_data/plutus-v4-eval/cases.json"))
}

fn language(case: &Value) -> Language {
    match case["language"].as_str().unwrap() {
        "PlutusV1" => Language::PlutusV1,
        "PlutusV2" => Language::PlutusV2,
        "PlutusV3" => Language::PlutusV3,
        "PlutusV4" => Language::PlutusV4,
        other => panic!("unknown language {other}"),
    }
}

fn costs(case: &Value) -> Vec<i64> {
    serde_json::from_value(case["cost_model"].clone()).unwrap()
}

fn run(case: &Value, costs: &[i64]) -> Result<ScriptEvalResult, String> {
    let script = hex::decode(case["script"].as_str().unwrap()).unwrap();
    let args: Vec<PlutusData> = case["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| minicbor::decode(&hex::decode(arg.as_str().unwrap()).unwrap()).unwrap())
        .collect();
    let args: Vec<&PlutusData> = args.iter().collect();
    let max = ExUnits {
        mem: case["max_units"][0].as_u64().unwrap(),
        steps: case["max_units"][1].as_u64().unwrap(),
    };
    eval_native(language(case), &script, &args, costs, max)
        .map(|(result, _)| result)
        .map_err(|e| format!("{}: refused {e:?}", case["name"]))
}

/// The ledger's units for a script it ran, or none for one that failed.
fn ledger_units(case: &Value) -> Option<[u64; 2]> {
    let haskell = &case["haskell"];
    match (haskell.get("ran"), haskell.get("failed")) {
        (Some(ran), None) => Some(serde_json::from_value(ran.clone()).unwrap()),
        (None, Some(_)) => None,
        _ => panic!("{}: neither ran nor failed", case["name"]),
    }
}

/// The verdict and units of `case`, with the units only for a success.
fn outcome(result: &ScriptEvalResult) -> (bool, Option<[u64; 2]>) {
    let units = [result.units.mem, result.units.steps];
    (result.success, result.success.then_some(units))
}

fn agrees(case: &Value) -> Result<(), String> {
    let result = run(case, &costs(case))?;
    let ledger = ledger_units(case);
    let wanted = (ledger.is_some(), ledger);
    let got = outcome(&result);
    if got != wanted {
        return Err(format!(
            "{}: pallas {got:?} {:?}, ledger {wanted:?}",
            case["name"],
            result.failure.map(|f| f.message)
        ));
    }
    match (ledger, result.failure) {
        (None, Some(f)) if f.message == "Explicit error term" => Ok(()),
        (None, f) => Err(format!(
            "{}: failed for another reason {:?}",
            case["name"],
            f.map(|f| f.message)
        )),
        (Some(_), _) => Ok(()),
    }
}

#[test]
fn a_script_the_ledger_failed_fails_on_its_error_term() {
    let failed: Vec<_> = fixture()
        .into_iter()
        .filter(|c| ledger_units(c).is_none())
        .collect();
    assert_eq!(failed.len(), 1);
    for case in &failed {
        assert_eq!(agrees(case), Ok(()));
    }
}

#[test]
fn plutus_v4_scripts_run_in_the_ledger_units() {
    let v4: Vec<_> = fixture()
        .into_iter()
        .filter(|c| language(c) == Language::PlutusV4)
        .collect();
    assert_eq!(v4.len(), 4);
    for case in &v4 {
        assert_eq!(agrees(case), Ok(()));
    }
}

#[test]
fn a_plutus_v3_script_runs_in_the_ledger_units() {
    let v3: Vec<_> = fixture()
        .into_iter()
        .filter(|c| language(c) == Language::PlutusV3)
        .collect();
    assert_eq!(v3.len(), 1);
    assert_eq!(agrees(&v3[0]), Ok(()));
}

/// Every case of the file `PLUTUS_EVAL_CASES` names, counted by language and agreement.
#[test]
#[ignore]
fn every_captured_script_agrees_with_the_ledger() {
    let path = std::env::var("PLUTUS_EVAL_CASES").unwrap();
    let all = cases(&std::fs::read_to_string(path).unwrap());
    let mut counts = std::collections::BTreeMap::<(String, bool), usize>::new();
    let mut disagreements = Vec::new();
    for case in &all {
        let agreed = agrees(case);
        let language = case["language"].as_str().unwrap().to_string();
        *counts.entry((language, agreed.is_ok())).or_default() += 1;
        disagreements.extend(agreed.err());
    }
    for ((language, agreed), n) in &counts {
        println!("{language} agreed={agreed} {n}");
    }
    for d in &disagreements {
        println!("disagreement {d}");
    }
    assert!(disagreements.is_empty());
}
