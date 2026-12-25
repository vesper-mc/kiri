package kiri.headless;

import java.lang.reflect.Method;
import java.lang.reflect.RecordComponent;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Map;
import java.util.OptionalLong;
import java.util.Set;

final class EmptyDevice {
    private static final String NAME = "None";
    private static final int DEFAULT_LIMIT = 16_384;
    private static final long LONG_LIMIT = 1L << 31;
    private static final Map<String, Integer> LIMITS = Map.of(
            "maxAnisotropy", 1,
            "minUniformOffsetAlignment", 16,
            "maxColorAttachments", 8,
            "maxTexelBufferElements", 1 << 27);
    private static final Set<String> FEATURES = Set.of(
            "isZZeroToOne", "shaderDrawParameters", "multiDrawDirectInterleaved", "multiDrawDirectSeparate",
            "multiDrawIndirect", "drawIndirect", "nonZeroFirstInstance");

    private EmptyDevice() {}

    static Object create(Class<?> type) throws ReflectiveOperationException {
        NativeMemory memory = new NativeMemory(type.getClassLoader());
        EmptyBuffers buffers = new EmptyBuffers(memory);
        Object information = describe(type.getMethod("getDeviceInfo").getReturnType());
        Object encoder = createEncoder(type.getMethod("createCommandEncoder").getReturnType(), memory, buffers);
        return EmptyObject.of(type, Map.of(
                "getDeviceInfo", EmptyObject.always(information),
                "createCommandEncoder", EmptyObject.always(encoder),
                "createBuffer", (method, arguments) ->
                        buffers.create(method.getReturnType(), sizeOf(arguments[2]), (int) arguments[1]),
                "createTexture", EmptyDevice::createTexture,
                "createTextureView", EmptyDevice::createTextureView,
                "createSampler", EmptyDevice::createSampler,
                "createTimestampQueryPool", EmptyDevice::createQueryPool));
    }

    private static Object createEncoder(Class<?> type, NativeMemory memory, EmptyBuffers buffers)
            throws ReflectiveOperationException {
        Object transientMemory = buffers.createTransientMemory(type.getMethod("transientMemory").getReturnType());
        return EmptyObject.of(type, Map.of(
                "transientMemory", EmptyObject.always(transientMemory),
                "submit", (method, arguments) -> {
                    memory.endFrame();
                    return null;
                }));
    }

    private static long sizeOf(Object sizeOrContents) {
        return sizeOrContents instanceof ByteBuffer contents ? contents.remaining() : (long) sizeOrContents;
    }

    private static Object createTexture(Method method, Object[] arguments) {
        int width = (int) arguments[3];
        int height = (int) arguments[4];
        return EmptyObject.of(method.getReturnType(), Map.of(
                "getLabel", EmptyObject.always(arguments[0]),
                "usage", EmptyObject.always(arguments[1]),
                "getFormat", EmptyObject.always(arguments[2]),
                "getWidth", (getter, level) -> Math.max(1, width >> (int) level[0]),
                "getHeight", (getter, level) -> Math.max(1, height >> (int) level[0]),
                "getDepthOrLayers", EmptyObject.always(arguments[5]),
                "getMipLevels", EmptyObject.always(arguments[6])));
    }

    private static Object createTextureView(Method method, Object[] arguments) {
        Object texture = arguments[0];
        int baseLevel = (int) arguments[1];
        EmptyObject.Answer sizeOfTexture = (getter, level) -> texture.getClass()
                .getInterfaces()[0]
                .getMethod(getter.getName(), int.class)
                .invoke(texture, (int) level[0] + baseLevel);
        return EmptyObject.of(method.getReturnType(), Map.of(
                "texture", EmptyObject.always(texture),
                "baseMipLevel", EmptyObject.always(baseLevel),
                "mipLevels", EmptyObject.always(arguments[2]),
                "getWidth", sizeOfTexture,
                "getHeight", sizeOfTexture));
    }

    private static Object createSampler(Method method, Object[] arguments) {
        return EmptyObject.of(method.getReturnType(), Map.of(
                "getAddressModeU", EmptyObject.always(arguments[0]),
                "getAddressModeV", EmptyObject.always(arguments[1]),
                "getMinFilter", EmptyObject.always(arguments[2]),
                "getMagFilter", EmptyObject.always(arguments[3]),
                "getMaxAnisotropy", EmptyObject.always(arguments[4]),
                "getMaxLod", EmptyObject.always(arguments[5])));
    }

    private static Object createQueryPool(Method method, Object[] arguments) {
        return EmptyObject.of(method.getReturnType(), Map.of(
                "size", EmptyObject.always(arguments[0]),
                "getValues", (getter, range) -> {
                    OptionalLong[] values = new OptionalLong[(int) range[1]];
                    Arrays.fill(values, OptionalLong.of(0));
                    return values;
                }));
    }

    private static Object describe(Class<?> type) throws ReflectiveOperationException {
        RecordComponent[] components = type.getRecordComponents();
        Object[] values = new Object[components.length];
        for (int index = 0; index < components.length; index++) {
            values[index] = describe(components[index].getName(), components[index].getType());
        }

        return Records.create(type, values);
    }

    private static Object describe(String name, Class<?> type) throws ReflectiveOperationException {
        if (type == boolean.class) {
            return FEATURES.contains(name);
        }

        if (type == int.class) {
            return LIMITS.getOrDefault(name, DEFAULT_LIMIT);
        }

        if (type == long.class) {
            return LONG_LIMIT;
        }

        if (type == float.class) {
            return 1F;
        }

        if (type == String.class) {
            return NAME;
        }

        if (type == Set.class) {
            return Set.of();
        }

        return type.isEnum() ? type.getEnumConstants()[0] : describe(type);
    }
}
