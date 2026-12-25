package kiri.headless;

import java.io.IOException;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;
import java.util.Map;

final class GamePatcher implements ClassFileTransformer {
    private final Map<String, GamePatch> patches;

    GamePatcher(Map<String, GamePatch> patches) {
        this.patches = patches;
    }

    @Override
    public byte[] transform(
            ClassLoader loader, String name, Class<?> redefined, ProtectionDomain domain, byte[] contents) {
        GamePatch patch = name == null ? null : patches.get(name);
        if (patch == null) {
            return null;
        }

        try {
            return apply(patch, loader, contents);
        } catch (RuntimeException | IOException exception) {
            patch.reportFailure(exception);
            return null;
        }
    }

    static byte[] apply(GamePatch patch, ClassLoader loader, byte[] contents) throws IOException {
        ClassFile classFile = classFile(loader);
        ClassModel model = classFile.parse(contents);
        return classFile.transformClass(model, patch.edit().of(new GameClasses(classFile, loader), model));
    }

    private static ClassFile classFile(ClassLoader loader) {
        ClassHierarchyResolver resolver = ClassHierarchyResolver.ofResourceParsing(loader)
                .orElse(ClassHierarchyResolver.defaultResolver());
        return ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(resolver));
    }
}
