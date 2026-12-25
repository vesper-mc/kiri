package kiri.headless.console;

import java.io.IOException;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.constantpool.ClassEntry;
import java.lang.reflect.AccessFlag;
import java.util.List;
import java.util.Optional;
import java.util.stream.Stream;

public final class MemberCheck {
    private MemberCheck() {}

    public static List<String> missing(ClassLoader game) throws IOException {
        Stream.Builder<String> missing = Stream.builder();
        for (GameType type : GameType.values()) {
            if (read(game, type.internalName()).isEmpty()) {
                missing.add(type.internalName());
            }
        }

        for (GameMember member : GameMember.values()) {
            if (!exists(game, member.owner(), member)) {
                missing.add(member.owner() + "." + member.memberName() + member.descriptor());
            }
        }

        return missing.build().toList();
    }

    private static boolean exists(ClassLoader game, String owner, GameMember member) throws IOException {
        Optional<ClassModel> found = read(game, owner);
        if (found.isEmpty()) {
            return false;
        }

        ClassModel model = found.get();
        if (member.isField()) {
            return model.fields().stream()
                    .anyMatch(field -> field.fieldName().equalsString(member.memberName())
                            && field.fieldType().equalsString(member.descriptor()));
        }

        boolean isDeclared = model.methods().stream()
                .anyMatch(method -> method.methodName().equalsString(member.memberName())
                        && method.methodType().equalsString(member.descriptor())
                        && method.flags().has(AccessFlag.PUBLIC));
        if (isDeclared || member.isConstructor()) {
            return isDeclared;
        }

        Optional<String> parent = model.superclass().map(ClassEntry::asInternalName);
        return parent.isPresent() && exists(game, parent.get(), member);
    }

    private static Optional<ClassModel> read(ClassLoader game, String name) throws IOException {
        try (InputStream stream = game.getResourceAsStream(name + ".class")) {
            return stream == null ? Optional.empty() : Optional.of(ClassFile.of().parse(stream.readAllBytes()));
        }
    }
}
