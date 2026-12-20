use kiri_meta::maven::{InvalidMavenCoordinate, MavenCoordinate, normalize_repository_url};

#[test]
fn parses_standard_coordinate_and_builds_path_and_url() {
    let coordinate = MavenCoordinate::parse("net.fabricmc:fabric-loader:0.16.9").unwrap();

    assert_eq!(coordinate.group, "net.fabricmc");
    assert_eq!(coordinate.artifact, "fabric-loader");
    assert_eq!(coordinate.version, "0.16.9");
    assert_eq!(coordinate.classifier, None);
    assert_eq!(coordinate.extension, "jar");
    assert_eq!(
        coordinate.path(),
        "net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
    );
    assert_eq!(
        coordinate.url("https://maven.fabricmc.net/"),
        "https://maven.fabricmc.net/net/fabricmc/fabric-loader/0.16.9/fabric-loader-0.16.9.jar"
    );
    assert_eq!(
        coordinate.key(),
        ("net.fabricmc", "fabric-loader", None, "jar")
    );
}

#[test]
fn parses_classifier_and_extension() {
    let coordinate =
        MavenCoordinate::parse("de.oceanlabs.mcp:mcp_config:1.20.1-20230612.114412:srg@zip")
            .unwrap();

    assert_eq!(coordinate.classifier, Some("srg"));
    assert_eq!(coordinate.extension, "zip");
    assert_eq!(
        coordinate.path(),
        "de/oceanlabs/mcp/mcp_config/1.20.1-20230612.114412/mcp_config-1.20.1-20230612.114412-srg.zip"
    );
}

#[test]
fn rejects_invalid_or_unsafe_coordinates() {
    for bad in [
        "",
        "a:b",
        "a:b:c:d:e",
        "a..b:c:1.0",
        "a:../c:1.0",
        "a:b:1.0/x",
        "a:b:1.0\\x",
        "a:b:1.0@../jar",
        ".a:b:1.0",
    ] {
        assert_eq!(
            MavenCoordinate::parse(bad),
            Err(InvalidMavenCoordinate {
                coordinate: bad.to_owned(),
            }),
            "accepted {bad:?}"
        );
    }
}

#[test]
fn normalizes_legacy_forge_maven_urls() {
    assert_eq!(
        normalize_repository_url("http://files.minecraftforge.net/maven/"),
        "https://maven.minecraftforge.net/"
    );
    assert_eq!(
        normalize_repository_url("https://files.minecraftforge.net/maven"),
        "https://maven.minecraftforge.net"
    );
    assert_eq!(
        normalize_repository_url("https://maven.fabricmc.net/"),
        "https://maven.fabricmc.net/"
    );
}
