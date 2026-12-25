package kiri.headless.console;

import java.lang.invoke.MethodHandle;
import java.lang.invoke.MethodHandles;
import java.lang.invoke.MethodType;
import java.lang.reflect.Field;
import java.util.EnumMap;
import java.util.Map;

final class GameAccess {
    private final ClassLoader loader;
    private final Map<GameMember, MethodHandle> members = new EnumMap<>(GameMember.class);
    private final Map<GameType, Class<?>> types = new EnumMap<>(GameType.class);

    GameAccess(ClassLoader loader) {
        this.loader = loader;
    }

    @SuppressWarnings("unchecked")
    <T> T use(GameMember member, Object... arguments) {
        try {
            return (T) members.computeIfAbsent(member, this::find).invokeWithArguments(arguments);
        } catch (RuntimeException | Error exception) {
            throw exception;
        } catch (Throwable exception) {
            throw new IllegalStateException(exception);
        }
    }

    boolean is(GameType type, Object value) {
        return types.computeIfAbsent(type, unknown -> load(unknown.internalName())).isInstance(value);
    }

    private MethodHandle find(GameMember member) {
        Class<?> owner = load(member.owner());
        MethodHandles.Lookup lookup = MethodHandles.publicLookup();
        try {
            if (member.isField()) {
                Field field = owner.getDeclaredField(member.memberName());
                field.setAccessible(true);
                return lookup.unreflectGetter(field);
            }

            Class<?>[] parameters =
                    MethodType.fromMethodDescriptorString(member.descriptor(), loader).parameterArray();
            return member.isConstructor()
                    ? lookup.unreflectConstructor(owner.getConstructor(parameters))
                    : lookup.unreflect(owner.getMethod(member.memberName(), parameters));
        } catch (ReflectiveOperationException exception) {
            throw new IllegalStateException("this Minecraft version has no " + member, exception);
        }
    }

    private Class<?> load(String internalName) {
        try {
            return Class.forName(internalName.replace('/', '.'), false, loader);
        } catch (ClassNotFoundException exception) {
            throw new IllegalStateException("this Minecraft version has no " + internalName, exception);
        }
    }
}
