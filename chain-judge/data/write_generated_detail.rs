
/// Writes each generated value's verdict against the ledger's reading, and the leaves of the values `GENERATED_DETAIL_CHOSEN` names, to `GENERATED_DETAIL_OUT`.
#[test]
#[ignore]
fn write_generated_detail() {
    let out = std::env::var("GENERATED_DETAIL_OUT").unwrap();
    let chosen = std::env::var("GENERATED_DETAIL_CHOSEN").unwrap_or_default();
    let chosen = chosen.split(',').collect::<Vec<_>>();
    let values = generated_values(include_str!(
        "../../../test_data/dijkstra-generated-values.txt"
    ));
    let mut readings = generated_readings(include_str!(
        "../../../test_data/dijkstra-generated-readings.txt"
    ));
    let mut lines = vec![format!(
        "ledger_commit\t{}",
        generated_readings_commit().unwrap_or("unknown")
    )];
    for (name, value_hex) in &values {
        let ledger = values_by_path(
            readings
                .remove(name)
                .unwrap_or_default()
                .into_iter()
                .filter(|(path, _)| !UNCOMPUTED_PATHS.contains(&path.as_str()))
                .collect(),
        );
        let pallas = values_by_path(pallas_reading(name, generated(value_hex)).leaves);
        let kind = name.split('-').next().unwrap();
        let verdict = if ledger == pallas { "equal" } else { "differs" };
        lines.push(format!(
            "value\t{name}\t{kind}\t{}\t{}\t{verdict}",
            ledger.len(),
            pallas.len()
        ));
        if chosen.contains(name) {
            let paths = ledger.keys().chain(pallas.keys()).collect::<BTreeSet<_>>();
            for path in paths {
                lines.push(format!(
                    "leaf\t{name}\t{path}\t{}\t{}",
                    written(ledger.get(path)),
                    written(pallas.get(path))
                ));
            }
        }
    }
    std::fs::write(out, lines.join("\n") + "\n").unwrap();
}
