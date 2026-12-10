
/// Writes each generated value's verdict at this revision to `GENERATED_LADDER_OUT`: refused with the decoder's error, differs with the first paths read otherwise than the ledger reads them, or equal.
#[test]
#[ignore]
fn write_generated_ladder() {
    let out = std::env::var("GENERATED_LADDER_OUT").unwrap();
    let values = generated_values(include_str!(
        "../../../test_data/dijkstra-generated-values.txt"
    ));
    let mut readings = generated_readings(include_str!(
        "../../../test_data/dijkstra-generated-readings.txt"
    ));
    std::panic::set_hook(Box::new(|_| {}));
    let mut lines = vec![];
    for (name, value_hex) in &values {
        let ledger = values_by_path(
            readings
                .remove(name)
                .unwrap_or_default()
                .into_iter()
                .filter(|(path, _)| !UNCOMPUTED_PATHS.contains(&path.as_str()))
                .collect(),
        );
        let bytes = generated(value_hex);
        let line = match std::panic::catch_unwind(|| pallas_reading(name, bytes)) {
            Err(payload) => {
                let message = payload
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                let reason = message
                    .split_once("must decode: ")
                    .map_or(message.as_str(), |(_, e)| e)
                    .replace(['\t', '\n'], " ");
                format!("{name}\trefused\t{reason}")
            }
            Ok(reading) => {
                let pallas = values_by_path(reading.leaves);
                let differing = ledger
                    .keys()
                    .chain(pallas.keys())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .filter(|path| ledger.get(*path) != pallas.get(*path))
                    .cloned()
                    .collect::<Vec<_>>();
                if differing.is_empty() {
                    format!("{name}\tequal\t")
                } else {
                    format!("{name}\tdiffers\t{}", differing.join(" "))
                }
            }
        };
        lines.push(line);
    }
    std::fs::write(out, lines.join("\n") + "\n").unwrap();
}
