package kiri.headless;

import java.lang.reflect.Array;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.Map;

public final class EmptyBackend {
    static final String UNSUPPORTED = "this Minecraft version cannot run without rendering; try --headless offscreen";

    private static final String NAME = "None";
    private static final String FRONTEND_DEVICE = "com.mojang.renderpearl.frontend.FrontendGpuDevice";
    private static final String BACKEND_DEVICE = "com.mojang.renderpearl.backend.api.GpuDeviceBackend";
    private static final String SDL_VIDEO = "org.lwjgl.sdl.SDLVideo";

    private EmptyBackend() {}

    public static Object[] all(Class<?> backendType) {
        ClassLoader game = backendType.getClassLoader();
        Object[] backends = (Object[]) Array.newInstance(backendType, 1);
        backends[0] = EmptyObject.of(backendType, Map.of(
                "getName", EmptyObject.always(NAME),
                "createWindow", (method, arguments) -> createWindow(game, method, arguments),
                "createDevice", (method, arguments) -> createDevice(game, arguments)));
        return backends;
    }

    private static Object createWindow(ClassLoader game, Method method, Object[] arguments)
            throws ReflectiveOperationException {
        Class<?>[] parameters = method.getParameterTypes();
        parameters[0] = CharSequence.class;
        return game.loadClass(SDL_VIDEO).getMethod("SDL_CreateWindow", parameters).invoke(null, arguments);
    }

    private static Object createDevice(ClassLoader game, Object[] arguments) {
        try {
            Class<?> backendDevice = game.loadClass(BACKEND_DEVICE);
            Object device = EmptyDevice.create(backendDevice);
            Constructor<?> constructor = game.loadClass(FRONTEND_DEVICE).getConstructors()[0];
            return constructor.newInstance(Arrays.stream(constructor.getParameterTypes())
                    .map(type -> type == backendDevice ? device : firstOfType(type, arguments))
                    .toArray());
        } catch (ReflectiveOperationException | RuntimeException | LinkageError error) {
            Agent.stop(UNSUPPORTED, error);
            return null;
        }
    }

    private static Object firstOfType(Class<?> type, Object[] arguments) {
        return Arrays.stream(arguments).filter(type::isInstance).findFirst().orElseThrow();
    }
}
