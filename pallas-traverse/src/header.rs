use std::borrow::Cow;
use std::ops::Deref;

use pallas_codec::minicbor;
use pallas_crypto::hash::Hash;
use pallas_primitives::{alonzo, babbage, byron};

#[cfg(feature = "unstable")]
use pallas_primitives::dijkstra;

use crate::{Era, Error, MultiEraHeader, OriginalHash, wellknown::GenesisValues};

impl<'b> MultiEraHeader<'b> {
    /// Decode a header given the era tag of the chainsync header envelope.
    ///
    /// Not the block wrapper tag. The wrapper counts Byron twice, so from
    /// Shelley onward the envelope tag is one less than the wrapper tag.
    pub fn decode(tag: u8, subtag: Option<u8>, cbor: &'b [u8]) -> Result<Self, Error> {
        match tag {
            0 => match subtag {
                Some(0) => {
                    let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                    Ok(MultiEraHeader::EpochBoundary(Cow::Owned(header)))
                }
                _ => {
                    let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                    Ok(MultiEraHeader::Byron(Cow::Owned(header)))
                }
            },
            1..=4 => {
                let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                Ok(MultiEraHeader::ShelleyCompatible(Cow::Owned(header)))
            }
            #[cfg(feature = "unstable")]
            5 | 6 => {
                let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                Ok(MultiEraHeader::BabbageCompatible(Cow::Owned(header)))
            }
            #[cfg(feature = "unstable")]
            7 => {
                let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                Ok(MultiEraHeader::Dijkstra(Cow::Owned(header)))
            }
            #[cfg(feature = "unstable")]
            unknown => Err(Error::UnknownEra(unknown.into())),
            #[cfg(not(feature = "unstable"))]
            _ => {
                let header = minicbor::decode(cbor).map_err(Error::invalid_cbor)?;
                Ok(MultiEraHeader::BabbageCompatible(Cow::Owned(header)))
            }
        }
    }

    /// The era whose header rule carries this value. The two shared shapes
    /// name the first era of their group rather than the era of the header.
    pub fn era(&self) -> Era {
        match self {
            MultiEraHeader::EpochBoundary(_) => Era::Byron,
            MultiEraHeader::Byron(_) => Era::Byron,
            MultiEraHeader::ShelleyCompatible(_) => Era::Shelley,
            MultiEraHeader::BabbageCompatible(_) => Era::Babbage,
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(_) => Era::Dijkstra,
        }
    }

    pub fn cbor(&self) -> &[u8] {
        match self {
            MultiEraHeader::EpochBoundary(x) => x.raw_cbor(),
            MultiEraHeader::ShelleyCompatible(x) => x.raw_cbor(),
            MultiEraHeader::BabbageCompatible(x) => x.raw_cbor(),
            MultiEraHeader::Byron(x) => x.raw_cbor(),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => x.raw_cbor(),
        }
    }

    pub fn number(&self) -> u64 {
        match self {
            MultiEraHeader::EpochBoundary(x) => x
                .consensus_data
                .difficulty
                .first()
                .cloned()
                .unwrap_or_default(),
            MultiEraHeader::ShelleyCompatible(x) => x.header_body.block_number,
            MultiEraHeader::BabbageCompatible(x) => x.header_body.block_number,
            MultiEraHeader::Byron(x) => x.consensus_data.2.first().cloned().unwrap_or_default(),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => x.header_body.block_number(),
        }
    }

    pub fn slot(&self) -> u64 {
        match self {
            MultiEraHeader::ShelleyCompatible(x) => x.header_body.slot,
            MultiEraHeader::BabbageCompatible(x) => x.header_body.slot,
            MultiEraHeader::EpochBoundary(x) => {
                let genesis = GenesisValues::default();
                genesis.relative_slot_to_absolute(x.consensus_data.epoch_id, 0)
            }
            MultiEraHeader::Byron(x) => {
                let genesis = GenesisValues::default();
                genesis.relative_slot_to_absolute(x.consensus_data.0.epoch, x.consensus_data.0.slot)
            }
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => x.header_body.slot(),
        }
    }

    pub fn hash(&self) -> Hash<32> {
        match self {
            MultiEraHeader::EpochBoundary(x) => x.original_hash(),
            MultiEraHeader::ShelleyCompatible(x) => x.original_hash(),
            MultiEraHeader::BabbageCompatible(x) => x.original_hash(),
            MultiEraHeader::Byron(x) => x.original_hash(),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => x.original_hash(),
        }
    }

    pub fn previous_hash(&self) -> Option<Hash<32>> {
        match self {
            MultiEraHeader::ShelleyCompatible(x) => x.header_body.prev_hash,
            MultiEraHeader::BabbageCompatible(x) => x.header_body.prev_hash,
            MultiEraHeader::EpochBoundary(x) => Some(x.prev_block),
            MultiEraHeader::Byron(x) => Some(x.prev_block),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => x.header_body.prev_hash(),
        }
    }

    pub fn vrf_vkey(&self) -> Option<&[u8]> {
        match self {
            MultiEraHeader::ShelleyCompatible(x) => Some(x.header_body.vrf_vkey.as_ref()),
            MultiEraHeader::BabbageCompatible(x) => Some(x.header_body.vrf_vkey.as_ref()),
            MultiEraHeader::EpochBoundary(_) => None,
            MultiEraHeader::Byron(_) => None,
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => Some(x.header_body.vrf_vkey().as_ref()),
        }
    }

    pub fn issuer_vkey(&self) -> Option<&[u8]> {
        match self {
            MultiEraHeader::ShelleyCompatible(x) => Some(x.header_body.issuer_vkey.as_ref()),
            MultiEraHeader::BabbageCompatible(x) => Some(x.header_body.issuer_vkey.as_ref()),
            MultiEraHeader::EpochBoundary(_) => None,
            MultiEraHeader::Byron(_) => None,
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => Some(x.header_body.issuer_vkey().as_ref()),
        }
    }

    pub fn leader_vrf_output(&self) -> Result<Vec<u8>, Error> {
        match self {
            MultiEraHeader::EpochBoundary(_) => Err(Error::InvalidEra(Era::Byron)),
            MultiEraHeader::ShelleyCompatible(x) => Ok(x.header_body.leader_vrf.0.to_vec()),
            MultiEraHeader::BabbageCompatible(x) => Ok(x.header_body.leader_vrf_output()),
            MultiEraHeader::Byron(_) => Err(Error::InvalidEra(Era::Byron)),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => Ok(x.header_body.leader_vrf_output()),
        }
    }

    pub fn nonce_vrf_output(&self) -> Result<Vec<u8>, Error> {
        match self {
            MultiEraHeader::EpochBoundary(_) => Err(Error::InvalidEra(Era::Byron)),
            MultiEraHeader::ShelleyCompatible(x) => Ok(x.header_body.nonce_vrf.0.to_vec()),
            MultiEraHeader::BabbageCompatible(x) => Ok(x.header_body.nonce_vrf_output()),
            MultiEraHeader::Byron(_) => Err(Error::InvalidEra(Era::Byron)),
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => Ok(x.header_body.nonce_vrf_output()),
        }
    }

    /// Returns whether this body carries a Leios certificate, or None for a
    /// header body without the field.
    pub fn block_body_contains_leios_cert(&self) -> Option<bool> {
        match self {
            #[cfg(feature = "unstable")]
            MultiEraHeader::Dijkstra(x) => match x.header_body.deref() {
                dijkstra::HeaderBody::Leios(body) => Some(body.block_body_contains_leios_cert),
                dijkstra::HeaderBody::Praos(_) => None,
            },
            _ => None,
        }
    }

    /// The endorser block this header announces. `None` both for a header
    /// body with no announcement field and for one that left it nil.
    #[cfg(feature = "unstable")]
    pub fn eb_announcement(&self) -> Option<&dijkstra::EbAnnouncement> {
        match self {
            MultiEraHeader::Dijkstra(x) => match x.header_body.deref() {
                dijkstra::HeaderBody::Leios(body) => match &body.eb_announcement {
                    pallas_primitives::Nullable::Some(a) => Some(a),
                    _ => None,
                },
                dijkstra::HeaderBody::Praos(_) => None,
            },
            _ => None,
        }
    }

    pub fn as_eb(&self) -> Option<&byron::EbbHead> {
        match self {
            MultiEraHeader::EpochBoundary(x) => Some(x.deref().deref()),
            _ => None,
        }
    }

    pub fn as_byron(&self) -> Option<&byron::BlockHead> {
        match self {
            MultiEraHeader::Byron(x) => Some(x.deref().deref()),
            _ => None,
        }
    }

    pub fn as_alonzo(&self) -> Option<&alonzo::Header> {
        match self {
            MultiEraHeader::ShelleyCompatible(x) => Some(x.deref().deref()),
            _ => None,
        }
    }

    pub fn as_babbage(&self) -> Option<&babbage::Header> {
        match self {
            MultiEraHeader::BabbageCompatible(x) => Some(x.deref()),
            _ => None,
        }
    }

    #[cfg(feature = "unstable")]
    pub fn as_dijkstra(&self) -> Option<&dijkstra::Header<'b>> {
        match self {
            MultiEraHeader::Dijkstra(x) => Some(x.deref()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MultiEraBlock;
    #[cfg(feature = "unstable")]
    use pallas_codec::utils::Bytes;
    #[cfg(feature = "unstable")]
    use std::collections::{BTreeMap, BTreeSet};

    fn header_of(block_str: &str) -> Vec<u8> {
        let cbor = hex::decode(block_str).unwrap();
        let block = MultiEraBlock::decode(&cbor).unwrap();
        block.header().cbor().to_vec()
    }

    #[cfg(feature = "unstable")]
    fn dijkstra_header_bytes() -> Vec<u8> {
        header_of(include_str!("../../test_data/dijkstra1.block"))
    }

    #[test]
    fn a_babbage_header_carries_no_leios_certificate_flag() {
        let raw = header_of(include_str!("../../test_data/babbage1.block"));
        let header = MultiEraHeader::decode(5, None, &raw).unwrap();

        assert_eq!(
            header.era(),
            Era::Babbage,
            "the fixture must read as its own era, or the answer below is about the wrong header"
        );
        assert_eq!(
            header.block_body_contains_leios_cert(),
            None,
            "only Dijkstra's header body has the field"
        );
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn dijkstra_header_decodes_as_dijkstra() {
        let raw = dijkstra_header_bytes();
        let header = MultiEraHeader::decode(7, None, &raw).unwrap();

        assert!(matches!(header, MultiEraHeader::Dijkstra(_)));
        assert_eq!(header.era(), Era::Dijkstra);
        assert!(header.as_dijkstra().is_some());
        assert_eq!(header.block_body_contains_leios_cert(), Some(false));
        assert!(header.eb_announcement().is_none());
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn a_praos_dijkstra_header_has_no_leios_fields() {
        let raw = dijkstra_header_bytes();
        let as_conway = MultiEraHeader::decode(6, None, &raw).unwrap();
        let ten_fields = as_conway.as_babbage().unwrap();
        let praos = minicbor::to_vec(ten_fields).unwrap();
        let header = MultiEraHeader::decode(7, None, &praos).unwrap();

        assert_eq!(header.era(), Era::Dijkstra);
        assert_eq!(header.number(), 4255);
        assert_eq!(header.slot(), 86463);
        assert_eq!(
            header.hash(),
            pallas_crypto::hash::Hasher::<256>::hash(&praos)
        );
        assert_eq!(
            header
                .previous_hash()
                .map(|hash| hash.to_string())
                .as_deref(),
            Some("802112126cc600a6afc5193a0150aafd9f6563bec28207df7e6c20cc62e95f8e")
        );
        assert_eq!(
            header.issuer_vkey(),
            Some(ten_fields.header_body.issuer_vkey.as_ref())
        );
        assert_eq!(
            header.vrf_vkey(),
            Some(ten_fields.header_body.vrf_vkey.as_ref())
        );
        assert_eq!(header.block_body_contains_leios_cert(), None);
        assert!(header.eb_announcement().is_none());
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn a_header_that_announces_an_endorser_block_says_so() {
        let raw = header_of(include_str!("../../test_data/dijkstra8.block"));
        let header = MultiEraHeader::decode(7, None, &raw).unwrap();

        assert_eq!(header.era(), Era::Dijkstra);
        assert_eq!(header.block_body_contains_leios_cert(), Some(true));

        let announcement = header
            .eb_announcement()
            .expect("dijkstra8 announces an endorser block");
        assert_eq!(announcement.eb_size, 39_495);
        assert_eq!(
            hex::encode(announcement.eb_hash),
            "de5f4b812d0e6dc3129510c6663de4ea99bbd6bf019ec2d541853242926fd446"
        );
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn the_certificate_flag_and_the_announcement_are_read_separately() {
        let raw = header_of(include_str!("../../test_data/dijkstra9.block"));
        let header = MultiEraHeader::decode(7, None, &raw).unwrap();
        assert_eq!(header.block_body_contains_leios_cert(), Some(true));
        assert!(
            header.eb_announcement().is_none(),
            "dijkstra9 certifies without announcing"
        );

        let raw = header_of(include_str!("../../test_data/dijkstra11.block"));
        let header = MultiEraHeader::decode(7, None, &raw).unwrap();
        assert_eq!(header.block_body_contains_leios_cert(), Some(false));
        assert!(
            header.eb_announcement().is_none(),
            "dijkstra11 neither certifies nor announces"
        );
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn an_earlier_era_header_has_no_leios_fields_at_all() {
        let raw = header_of(include_str!("../../test_data/conway1.block"));
        let header = MultiEraHeader::decode(6, None, &raw).unwrap();

        assert_eq!(header.era(), Era::Babbage);
        assert_eq!(
            header.block_body_contains_leios_cert(),
            None,
            "a ten field header has no certificate flag to report"
        );
        assert!(header.eb_announcement().is_none());

        let dijkstra = header_of(include_str!("../../test_data/dijkstra9.block"));
        let dijkstra = MultiEraHeader::decode(7, None, &dijkstra).unwrap();
        assert!(dijkstra.eb_announcement().is_none());
        assert_ne!(
            dijkstra.block_body_contains_leios_cert(),
            header.block_body_contains_leios_cert(),
            "the flag is what separates the two, and it does"
        );
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn envelope_tag_seven_reads_the_slot_the_fixture_record_names() {
        let raw = header_of(include_str!("../../test_data/dijkstra2.block"));

        let header = MultiEraHeader::decode(7, None, &raw).unwrap();

        assert_eq!(header.era(), Era::Dijkstra);
        assert_eq!(header.slot(), 86855);
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn the_conway_tag_reads_a_dijkstra_header_as_babbage_and_drops_two_fields() {
        let raw = dijkstra_header_bytes();

        let as_conway = MultiEraHeader::decode(6, None, &raw).unwrap();
        assert!(matches!(as_conway, MultiEraHeader::BabbageCompatible(_)));
        assert_eq!(as_conway.era(), Era::Babbage);

        let as_dijkstra = MultiEraHeader::decode(7, None, &raw).unwrap();
        assert_eq!(as_conway.number(), as_dijkstra.number());
        assert_eq!(as_conway.slot(), as_dijkstra.slot());

        assert_eq!(
            as_conway.block_body_contains_leios_cert(),
            None,
            "a header decoded through the Conway tag cannot report Leios fields"
        );

        let short = minicbor::to_vec(as_conway.as_babbage().unwrap()).unwrap();
        assert!(
            short.len() < raw.len(),
            "the ten field encoder writes back fewer bytes than it read"
        );
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn unknown_envelope_tag_is_refused() {
        let raw = header_of(include_str!("../../test_data/conway1.block"));

        for tag in [8u8, 9, 200] {
            let err = MultiEraHeader::decode(tag, None, &raw)
                .expect_err("an unknown envelope tag must be refused, not decoded as Babbage");
            assert!(
                matches!(err, Error::UnknownEra(t) if t == u16::from(tag)),
                "envelope tag {tag} gave {err:?}"
            );
        }
    }

    #[cfg(not(feature = "unstable"))]
    #[test]
    fn an_unknown_envelope_tag_decodes_as_babbage_without_the_feature() {
        let raw = header_of(include_str!("../../test_data/conway1.block"));

        for tag in [7u8, 8, 9, 200] {
            let header = match MultiEraHeader::decode(tag, None, &raw) {
                Ok(header) => header,
                Err(err) => panic!("envelope tag {tag} gave {err:?}"),
            };
            assert!(
                matches!(header, MultiEraHeader::BabbageCompatible(_)),
                "envelope tag {tag} decoded as something other than Babbage"
            );
            assert_eq!(header.era(), Era::Babbage, "envelope tag {tag}");
        }
    }

    #[test]
    fn conway_header_still_decodes() {
        let raw = header_of(include_str!("../../test_data/conway1.block"));

        let header = MultiEraHeader::decode(6, None, &raw).unwrap();
        assert!(matches!(header, MultiEraHeader::BabbageCompatible(_)));
        assert_eq!(header.era(), Era::Babbage);
        #[cfg(feature = "unstable")]
        assert_eq!(header.block_body_contains_leios_cert(), None);
    }

    #[test]
    fn every_header_variant_names_its_era() {
        #[allow(unused_mut)]
        let mut cases = vec![
            (
                0u8,
                header_of(include_str!("../../test_data/byron1.block")),
                Era::Byron,
            ),
            (
                1,
                header_of(include_str!("../../test_data/shelley1.block")),
                Era::Shelley,
            ),
            (
                6,
                header_of(include_str!("../../test_data/conway1.block")),
                Era::Babbage,
            ),
        ];
        #[cfg(feature = "unstable")]
        cases.push((7, dijkstra_header_bytes(), Era::Dijkstra));

        for (tag, raw, era) in cases {
            assert_eq!(
                MultiEraHeader::decode(tag, None, &raw).unwrap().era(),
                era,
                "envelope tag {tag}"
            );
        }
    }

    /// The node's reading of each header in a readings file, as the CBOR of each column, by header name.
    #[cfg(feature = "unstable")]
    fn header_readings(
        file: &'static str,
    ) -> BTreeMap<&'static str, BTreeMap<&'static str, &'static str>> {
        let mut lines = file.lines();
        let columns = lines
            .next()
            .unwrap_or_default()
            .split(' ')
            .collect::<Vec<_>>();
        lines
            .map(|line| {
                let fields = line.split(' ').collect::<Vec<_>>();
                assert_eq!(
                    fields.len(),
                    columns.len(),
                    "{}: a field for each column",
                    fields[0]
                );
                (
                    fields[0],
                    columns[1..]
                        .iter()
                        .copied()
                        .zip(fields[1..].iter().copied())
                        .collect(),
                )
            })
            .collect()
    }

    /// The CBOR of a value, as lowercase hex.
    #[cfg(feature = "unstable")]
    fn cbor_hex<T: minicbor::Encode<()>>(value: &T) -> String {
        hex::encode(minicbor::to_vec(value).unwrap())
    }

    /// The ledger's leader value, the natural number whose big endian bytes are a leader output.
    #[cfg(feature = "unstable")]
    fn leader_value(output: &[u8; 32]) -> pallas_primitives::BigInt {
        let start = output
            .iter()
            .position(|byte| *byte != 0)
            .unwrap_or(output.len());
        pallas_primitives::BigInt::BigUInt(output[start..].to_vec().into())
    }

    /// The ledger's nonce value, the Blake2b-256 of a nonce output.
    #[cfg(feature = "unstable")]
    fn nonce_value(output: &[u8]) -> pallas_primitives::Nonce {
        pallas_primitives::Nonce {
            variant: pallas_primitives::NonceVariant::Nonce,
            hash: Some(pallas_crypto::hash::Hasher::<256>::hash(output)),
        }
    }

    #[cfg(feature = "unstable")]
    #[test]
    fn dijkstra_header_accessors_read_as_the_node_reads_them() {
        let mut readings = header_readings(include_str!(
            "../../test_data/dijkstranet-header-readings.txt"
        ));
        readings.extend(header_readings(include_str!(
            "../../test_data/musashi-header-readings.txt"
        )));
        let test_data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../test_data");
        let mut forms = BTreeSet::new();

        for (name, reading) in &readings {
            let read = |extension: &str| {
                std::fs::read_to_string(test_data.join(format!("{name}.{extension}")))
                    .ok()
                    .map(|text| hex::decode(text.trim()).unwrap())
            };
            let block_bytes = read("block");
            let block = block_bytes
                .as_deref()
                .map(|bytes| MultiEraBlock::decode(bytes).unwrap());
            let header_bytes = read("header");
            let header = match (&block, &header_bytes) {
                (Some(block), _) => block.header(),
                (None, Some(bytes)) => MultiEraHeader::decode(7, None, bytes).unwrap(),
                (None, None) => panic!("{name} has no block or header fixture"),
            };
            let body = &header
                .as_dijkstra()
                .unwrap_or_else(|| panic!("{name} should read as a Dijkstra header"))
                .header_body;
            forms.insert(matches!(**body, dijkstra::HeaderBody::Leios(_)));

            let values = [
                ("number()", "block_no", Some(cbor_hex(&header.number()))),
                ("slot()", "slot", Some(cbor_hex(&header.slot()))),
                ("hash()", "hash", Some(cbor_hex(&header.hash()))),
                (
                    "previous_hash()",
                    "prev",
                    Some(cbor_hex(&header.previous_hash())),
                ),
                (
                    "issuer_vkey()",
                    "issuer_vk",
                    header
                        .issuer_vkey()
                        .map(|x| cbor_hex(&Bytes::from(x.to_vec()))),
                ),
                (
                    "vrf_vkey()",
                    "vrf_vk",
                    header
                        .vrf_vkey()
                        .map(|x| cbor_hex(&Bytes::from(x.to_vec()))),
                ),
                (
                    "leader_vrf_output()",
                    "leader_value",
                    Some(cbor_hex(&leader_value(
                        &header
                            .leader_vrf_output()
                            .unwrap()
                            .try_into()
                            .unwrap_or_else(|output: Vec<u8>| {
                                panic!("{name}: leader_vrf_output() of {} bytes", output.len())
                            }),
                    ))),
                ),
                (
                    "nonce_vrf_output()",
                    "nonce_value",
                    Some(cbor_hex(&nonce_value(&header.nonce_vrf_output().unwrap()))),
                ),
                (
                    "block_body_contains_leios_cert()",
                    "leios_cert",
                    header
                        .block_body_contains_leios_cert()
                        .map(|x| cbor_hex(&x)),
                ),
                (
                    "eb_announcement()",
                    "eb",
                    if reading.contains_key("eb") {
                        Some(cbor_hex(&header.eb_announcement()))
                    } else {
                        header.eb_announcement().map(cbor_hex)
                    },
                ),
            ];
            for (accessor, column, pallas) in values {
                assert_eq!(
                    pallas.as_deref(),
                    reading.get(column).copied(),
                    "{name}: {accessor} against the node's {column}"
                );
            }
        }
        assert_eq!(
            forms,
            BTreeSet::from([false, true]),
            "the readings hold headers of both the Praos and the Leios body form"
        );
    }
}
