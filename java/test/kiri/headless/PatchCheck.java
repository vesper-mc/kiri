package kiri.headless;

import java.io.IOException;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.stream.Collectors;

import kiri.headless.console.MemberCheck;

public final class PatchCheck {
    private static final List<String> MOD_LOADERS = List.of("net/minecraftforge/", "net/neoforged/");

    private PatchCheck() {}

    public static void main(String[] jars) throws IOException {
        URL[] game = new URL[jars.length];
        for (int i = 0; i < jars.length; i++) {
            game[i] = Path.of(jars[i]).toUri().toURL();
        }

        try (URLClassLoader loader = new URLClassLoader(game, null)) {
            boolean patchesFit = fit(loader, GamePatches.withoutRendering()) & fit(loader, ConsolePatches.all());
            List<String> missing = MemberCheck.missing(loader);
            missing.forEach(member -> System.out.println("MISSING " + member));
            System.exit(patchesFit && missing.isEmpty() ? 0 : 1);
        }
    }

    private static boolean fit(ClassLoader loader, Map<String, GamePatch> patches) {
        Map<String, GamePatch> gamePatches = new TreeMap<>(patches);
        gamePatches.keySet().removeIf(name -> MOD_LOADERS.stream().anyMatch(name::startsWith));
        boolean fits = true;
        for (Map.Entry<String, GamePatch> patch : gamePatches.entrySet()) {
            String problem = problem(loader, patch.getKey(), patch.getValue());
            System.out.println((problem == null ? "fits    " : "BROKEN  ") + patch.getKey()
                    + (problem == null ? "" : ": " + problem));
            fits &= problem == null;
        }

        return fits;
    }

    private static String problem(ClassLoader loader, String name, GamePatch patch) {
        try (InputStream stream = loader.getResourceAsStream(name + ".class")) {
            if (stream == null) {
                return "no such class";
            }

            byte[] original = stream.readAllBytes();
            Set<String> problems = verify(loader, GamePatcher.apply(patch, loader, original));
            problems.removeAll(verify(loader, original));
            return problems.isEmpty() ? null : problems.toString();
        } catch (IOException | RuntimeException exception) {
            return exception.toString();
        }
    }

    private static Set<String> verify(ClassLoader loader, byte[] contents) {
        ClassHierarchyResolver resolver = ClassHierarchyResolver.ofResourceParsing(loader)
                .orElse(ClassHierarchyResolver.defaultResolver());
        return ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(resolver)).verify(contents).stream()
                .map(VerifyError::getMessage)
                .collect(Collectors.toSet());
    }
}
