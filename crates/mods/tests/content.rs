use kiri_mods::content::ContentKind;

#[test]
fn kinds_name_themselves_and_their_file_extension() {
    [
        (ContentKind::Mod, "mod", ".jar"),
        (ContentKind::Plugin, "plugin", ".jar"),
        (ContentKind::ResourcePack, "resource pack", ".zip"),
        (ContentKind::ShaderPack, "shader pack", ".zip"),
        (ContentKind::DataPack, "datapack", ".zip"),
    ]
    .iter()
    .for_each(|(kind, name, extension)| {
        assert_eq!(kind.name(), *name);
        assert_eq!(kind.extension(), *extension);
    });
}
