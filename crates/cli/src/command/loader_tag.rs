use kiri_loader::{
    fabric::FabricVersion, forge::ForgeVersion, neoforge::NeoForgeVersion, paper::PaperVersion,
    quilt::QuiltVersion,
};

pub fn fabric_tag(version: &FabricVersion) -> Option<&'static str> {
    version.stable.then_some("stable")
}

pub fn quilt_tag(version: &QuiltVersion) -> Option<&'static str> {
    version.stable.then_some("stable")
}

pub fn neoforge_tag(version: &NeoForgeVersion) -> Option<&'static str> {
    version.stable.then_some("stable")
}

pub fn paper_tag(version: &PaperVersion) -> Option<&'static str> {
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
