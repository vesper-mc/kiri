use kiri_meta::forge::{InstallProfile, Promotions};

#[test]
fn parses_promotions_slim() {
    let promotions: Promotions = serde_json::from_str(
        r#"{
            "homepage": "https://files.minecraftforge.net/net/minecraftforge/forge/",
            "promos": {
                "1.20.1-recommended": "47.3.0",
                "1.20.1-latest": "47.3.12"
            }
        }"#,
    )
    .unwrap();

    assert_eq!(
        promotions
            .promos
            .get("1.20.1-recommended")
            .map(String::as_str),
        Some("47.3.0")
    );
    assert_eq!(
        promotions.promos.get("1.20.1-latest").map(String::as_str),
        Some("47.3.12")
    );
}

#[test]
fn parses_modern_install_profile() {
    let profile: InstallProfile = serde_json::from_str(
        r#"{
            "spec": 1,
            "version": "1.20.1-forge-47.3.0",
            "minecraft": "1.20.1",
            "path": "net.minecraftforge:forge:1.20.1-47.3.0:shim",
            "serverJarPath": "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}.jar",
            "json": "/version.json",
            "data": {
                "MAPPINGS": {
                    "client": "[de.oceanlabs.mcp:mcp_config:1.20.1-20230612.114412@zip]",
                    "server": "[de.oceanlabs.mcp:mcp_config:1.20.1-20230612.114412@zip]"
                }
            },
            "processors": [
                {
                    "sides": ["client"],
                    "jar": "net.minecraftforge:installertools:1.3.2",
                    "classpath": ["net.sf.jopt-simple:jopt-simple:5.0.4"],
                    "args": ["--input", "{MINECRAFT_JAR}"],
                    "outputs": {
                        "{MC_SLIM}": "{MC_SLIM_SHA}"
                    }
                }
            ],
            "libraries": []
        }"#,
    )
    .unwrap();

    let InstallProfile::Modern(modern) = profile else {
        panic!("expected modern install profile");
    };
    assert_eq!(modern.spec, 1);
    assert_eq!(modern.minecraft, "1.20.1");
    assert_eq!(
        modern.path.as_deref(),
        Some("net.minecraftforge:forge:1.20.1-47.3.0:shim")
    );
    assert_eq!(
        modern.server_jar_path.as_deref(),
        Some(
            "{LIBRARY_DIR}/net/minecraft/server/{MINECRAFT_VERSION}/server-{MINECRAFT_VERSION}.jar"
        )
    );
    assert_eq!(modern.json, "/version.json");
    assert_eq!(modern.processors.len(), 1);
    assert_eq!(modern.processors[0].sides, ["client"]);
    assert_eq!(
        modern.processors[0]
            .outputs
            .get("{MC_SLIM}")
            .map(String::as_str),
        Some("{MC_SLIM_SHA}")
    );
}

#[test]
fn parses_legacy_install_profile() {
    let profile: InstallProfile = serde_json::from_str(
        r#"{
            "install": {
                "profileName": "forge",
                "target": "1.12.2-forge1.12.2-14.23.5.2847",
                "path": "net.minecraftforge:forge:1.12.2-14.23.5.2847",
                "filePath": "forge-1.12.2-14.23.5.2847-universal.jar",
                "minecraft": "1.12.2"
            },
            "versionInfo": {
                "id": "1.12.2-forge1.12.2-14.23.5.2847",
                "inheritsFrom": "1.12.2",
                "mainClass": "net.minecraft.launchwrapper.Launch",
                "minecraftArguments": "--tweakClass net.minecraftforge.fml.common.launcher.FMLTweaker",
                "libraries": []
            }
        }"#,
    )
    .unwrap();

    let InstallProfile::Legacy(legacy) = profile else {
        panic!("expected legacy install profile");
    };
    assert_eq!(legacy.install.minecraft, "1.12.2");
    assert_eq!(
        legacy.install.file_path,
        "forge-1.12.2-14.23.5.2847-universal.jar"
    );
    assert_eq!(
        legacy.version_info.main_class.as_deref(),
        Some("net.minecraft.launchwrapper.Launch")
    );
}
