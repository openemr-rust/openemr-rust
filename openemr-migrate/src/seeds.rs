//! What a newly migrated database holds (`MG3.1`): the tables the
//! migrations seed, each with a digest of its rows, so that a target
//! somebody has changed since is told from one nobody has.

use openemr_schema::Table;
use sqlx::PgConnection;

use crate::run::Error;
use crate::verify::{Digest, target_digest};

/// The seeded columns that hold the time the migrations ran, which differs
/// from one database to the next: left out of the digests.
pub const MIGRATED_AT: [(&str, &str); 9] = [
    ("background_services", "next_run"),
    ("document_templates", "send_date"),
    ("facility", "date_created"),
    ("facility", "last_updated"),
    ("gacl_acl", "updated_date"),
    ("list_options", "last_updated"),
    ("list_options", "timestamp"),
    ("modules", "date"),
    ("openemr_postcalendar_categories", "pc_last_updated"),
];

/// Every schema table that holds rows once the migrations have run, with
/// their number and [`Digest::hex`]. A migration that changes seeded rows
/// changes this list: `tests/seeds.rs` fails, and prints it as it should be.
#[rustfmt::skip]
pub const SEEDED: &[(&str, u64, &str)] = &[
    ("automatic_notification", 2, "77f7757f4d85dad7d682518d1ee57803c10507945926e972936c85f4bf596df4"),
    ("background_services", 6, "6717cdeadb66b7f258d64e1e0360ee4b1c74d7dd2eded2624745ffbad444f277"),
    ("categories", 34, "38a66663c095c613423f11a2603db7bd59475b71374e8adf7a2bebc1d09e61de"),
    ("categories_seq", 1, "8a97b2b45599f0a1bad4fa7c18092d2e6193a403146a1550634539525f1de7ae"),
    ("ccda_components", 24, "69ad72387704c93917bc33066bfd5bcefaaceb369af8044eee902b5aabd8d506"),
    ("ccda_sections", 44, "20bf65c336cf708ae096b2d7e13e7671ca0f1d9aaddc79228ba272fd39b5a3b0"),
    ("clinical_plans", 9, "5a4750f5ad2b69c8486bbc7c25b6a33392e5ec7a1d975ff529e9391a951660db"),
    ("clinical_plans_rules", 23, "2717b94911649177e5fadedc35f9782fae9d67df9b4de63ee866679aabf44f75"),
    ("clinical_rules", 80, "4cbba252b26d877abd2dc5938354dd52a26f435fb52d70b52d5270c8b796559f"),
    ("code_types", 18, "6d03c835a1aea41d9a7ffd339b01c5fa81322996190c89ff925b27cfba0ab1fc"),
    ("codes", 15, "e8dcd8eb9859064bb04e7775a100b7749a67cb476afb0ae187d29f1c06aea434"),
    ("customlists", 4, "bba693cedb3c07a0a7c895743c681a7680a8edabe8595173c06b06733070a49d"),
    ("document_templates", 10, "ee1f13b194cec4e3ed6eab96a3f57686657a7e3adb84801e3c79989c2a9ca414"),
    ("documents_legal_categories", 4, "6258bddbbab339752124c9a67b1867df412250beee7443739a391c4b2006e149"),
    ("edi_sequences", 1, "ed19b8bec70f28fa8dd7ba1650aff1541dc87a1ca3f17e7729a4ee0e0e052a72"),
    ("enc_category_map", 37, "915a926bc4a34c3dcc01343e677993a64d1fd3773f967b299ebc718d4d8308b5"),
    ("facility", 1, "ac392b41bdb988e925d61540880754fd884698f0545f4b6fd7e3a08db22810e6"),
    ("fee_sheet_options", 10, "5d5c4feab711ad9eb30079170575dac5d88cc7833742873b7d57060013f5a120"),
    ("form_eye_mag_prefs", 37, "15e86419b98f30a7b1a07d8388f1a13b0c7b6abf7dab0e22b2a8cd8fc63af4c2"),
    ("form_observation_sequence", 1, "ed19b8bec70f28fa8dd7ba1650aff1541dc87a1ca3f17e7729a4ee0e0e052a72"),
    ("gacl_acl", 18, "9bbbc8a65b4faed1997c35bf25fa3485f9ff0e134ea88972205a348631b2d903"),
    ("gacl_acl_sections", 2, "74aec15a77bfd9671d95b2f821a495daee595d245fe1c50564a0a86cee15a514"),
    ("gacl_acl_seq", 1, "569e6c9a31ed16ec61f8879f2432f7bfad9bd4865f0f348bba220f64f42d62cc"),
    ("gacl_aco", 66, "fa18e6ec26fc6bafb0757b605135ec2b73be0eeb264ecc8efcc5f01e3e755455"),
    ("gacl_aco_map", 207, "055205a2adcf6580d0cb0f5c3bdcfdce85e05c839b6f35b11638eabb4ce936ed"),
    ("gacl_aco_sections", 13, "9afe49c1607f71b32892d4d5d11b5ff17008de496e85618c6a7d76ad4e9b385b"),
    ("gacl_aco_sections_seq", 1, "7dcc9b2069b0b9208491b5879b53bf6415e5a2b7cbc9ceb83f6405f736e5e61d"),
    ("gacl_aco_seq", 1, "e634555e1aa544daf81af801c370f479226a93ad74600d773009851138ab4707"),
    ("gacl_aro_groups", 7, "0709462afbfe6f6422e9bb79e5034734568bc37b1bce4d0796b900aa82cc0258"),
    ("gacl_aro_groups_id_seq", 1, "9511b1ed2f4825d3abbc777ffe29b971badfe2170c4bd0c8f709b530cf978bf1"),
    ("gacl_aro_groups_map", 18, "f3fc46498c9db6f2eba597214f9eb95928b2d48beb11a18953274e0df7ca3ebc"),
    ("gacl_aro_sections", 1, "7db21932db651d2c9c03a104eb028400ed5c5c09bfad21aa3676ea7a47e5d444"),
    ("gacl_aro_sections_seq", 1, "aa295b60c109a413075cdc54078b9dcdc79e730d893e18fe18d3b5d7be79177b"),
    ("gacl_aro_seq", 1, "1cf15a56413b9bc0c9e47dc06e6c83f971ef6f15f5e86331b9bbbf503bfc0f14"),
    ("gacl_phpgacl", 2, "2a3b3b7508f54d6c4f06342d6e0cc4cff6fa754a39bfa4e38f0488de9eaf4047"),
    ("insurance_type_codes", 26, "b5cbbfeeeac142dfc6705708825072dd04138f2fad35070e8ec55af018f167dc"),
    ("issue_types", 13, "42c31195189147dd9b163dd08382eae029c7a2c451fd887122e07928d9d5f036"),
    ("lang_languages", 1, "ff9e40f45d89f5439424fcd8af298d3a366c8ce889b7fb0246a1e990a3827990"),
    ("layout_group_properties", 29, "0d3cfc580d21e4346b0d6791bfa1324f3552e7647e56c85af85452f89b3dff5c"),
    ("layout_options", 197, "40c182a2b4a9880c7a93a2f7ce59c789afeb4875fe1917961243995920957fab"),
    ("list_options", 5702, "231ba3d631e7d75b0a37059608fede56874360ead409eabad2be345917e02414"),
    ("medex_icons", 37, "75e4654399ca898cf640eace9111a73c3133fe1ec71989db53d6009031fad4cb"),
    ("module_acl_sections", 5, "1738b4c257ada5559c74d3355f9c4fcbebfd4c34e8268318071abd143fce6711"),
    ("modules", 5, "44258ecbd4fddee39e273c68cb93e2532360790d5ba5579ca3c5f3baff9f27c1"),
    ("notification_settings", 1, "75d75515de1fe20f36a69ede4c21f20799f8862a32b406ebda6dfa811a5f0e9d"),
    ("openemr_module_vars", 19, "84d90973c492d3e5142af1e818b854b2d36afb156ddaec615272564dfdc88db7"),
    ("openemr_modules", 1, "dced1be1e71b62e9a6ccb3f92c351d0d893686cbf42378f563bf6661612584ad"),
    ("openemr_postcalendar_categories", 16, "d431449704b2dbdcc244434909ab16ff0fe17d05d28fe17cefb1a747fcf49dbd"),
    ("patient_portal_menu", 13, "687b0134f28144a3a242477355b8119399e7593221a1c8d2233276cbebabf811"),
    ("preference_value_sets", 83, "e24f57a96dc09500cb78886191f75325c217acdafcb91c859aad59fd96857ccc"),
    ("registry", 18, "b7a6d75a84ba20cbb14cbb659e09f4a6c8d7cc2ef77a5cd7ed3d2f0724537f21"),
    ("rule_action", 24, "f7df9d19c8d3675091f55df5bc785bcf32506f69c3c4b7035ca534d986f7c7eb"),
    ("rule_action_item", 21, "d6aecbb5833086ab450ea96548e683205fd0a2f049b78fa2f3bf194ebf8af059"),
    ("rule_filter", 288, "fba243ac805346e51c917188e6c2f4536fd77b5dd4c2d81ee7ca296645bc6e21"),
    ("rule_reminder", 80, "f09b77c5742a5d63b01f3c27beb6569d6a9029d7f9dbb6d61f2e33aaa5cff508"),
    ("rule_target", 56, "c66afe08d34b69ba81165c124c41d88692244a60db92e5165b87291bfb07d0be"),
    ("sequences", 1, "304257e589fe887161fc05de1f769299c4e4935595fe7675ac4d08d3e49a3ed3"),
    ("supported_external_dataloads", 66, "2c5931bcca5c8346e5d0185ab04ca3248a13e7c3b7d4708224c5b7ee439be4af"),
    ("user_settings", 19, "29bf354d2cbeb354205844cfd1a16e24b9b142f2e72b1cb5d0483aa55e50e8ac"),
    ("version", 1, "755a4fe1a3e30ca02f4b213c28b24650beba745960d10601f6e60550a6d0c74c"),
];

/// The digest of `table`'s rows in the target, without [`MIGRATED_AT`].
///
/// # Errors
///
/// [`Error`] when the table cannot be read.
pub async fn digest(pg: &mut PgConnection, table: &Table) -> Result<Digest, Error> {
    let mut table = table.clone();
    let name = table.name.to_ascii_lowercase();
    table
        .columns
        .retain(|c| !MIGRATED_AT.contains(&(name.as_str(), c.name.to_ascii_lowercase().as_str())));
    target_digest(pg, &table).await
}
