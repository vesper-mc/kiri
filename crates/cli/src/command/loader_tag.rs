use kiri_loader::{fabric::FabricVersion, forge::ForgeVersion};

pub fn fabric_tag(version: &FabricVersion) -> Option<&'static str> {
    version.stable.then_some("stable")
}

pub fn forge_tags(version: &ForgeVersion) -> Option<String> {
    let tags: Vec<&str> = [
        version.recommended.then_some("recommended"),
        version.latest.then_some("latest"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!tags.is_empty()).then(|| tags.join(", "))
}
