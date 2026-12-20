use kiri_cli::command::loader_tag::{fabric_tag, forge_tags, neoforge_tag, quilt_tag};
use kiri_loader::{
    fabric::FabricVersion, forge::ForgeVersion, neoforge::NeoForgeVersion, quilt::QuiltVersion,
};

fn forge(recommended: bool, latest: bool) -> ForgeVersion {
    ForgeVersion {
        version: "47.2.0".to_owned(),
        maven_version: "1.20.1-47.2.0".to_owned(),
        recommended,
        latest,
    }
}

#[test]
fn a_stable_fabric_loader_is_tagged() {
    let stable = FabricVersion {
        version: "0.16.9".to_owned(),
        stable: true,
    };
    let unstable = FabricVersion {
        stable: false,
        ..stable.clone()
    };

    assert_eq!(fabric_tag(&stable), Some("stable"));
    assert_eq!(fabric_tag(&unstable), None);
}

#[test]
fn stable_quilt_and_neoforge_versions_are_tagged() {
    let stable_quilt = QuiltVersion {
        version: "0.27.1".to_owned(),
        stable: true,
    };
    let beta_quilt = QuiltVersion {
        stable: false,
        ..stable_quilt.clone()
    };
    assert_eq!(quilt_tag(&stable_quilt), Some("stable"));
    assert_eq!(quilt_tag(&beta_quilt), None);

    let stable_neoforge = NeoForgeVersion {
        version: "21.1.72".to_owned(),
        stable: true,
    };
    let beta_neoforge = NeoForgeVersion {
        stable: false,
        ..stable_neoforge.clone()
    };
    assert_eq!(neoforge_tag(&stable_neoforge), Some("stable"));
    assert_eq!(neoforge_tag(&beta_neoforge), None);
}

#[test]
fn forge_tags_join_what_applies() {
    assert_eq!(
        forge_tags(&forge(true, true)).as_deref(),
        Some("recommended, latest")
    );
    assert_eq!(
        forge_tags(&forge(true, false)).as_deref(),
        Some("recommended")
    );
    assert_eq!(forge_tags(&forge(false, true)).as_deref(), Some("latest"));
    assert_eq!(forge_tags(&forge(false, false)), None);
}
