package kiri.headless;

import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

final class EmptyBuffers {
    private static final Runnable NOTHING = () -> {};

    private final NativeMemory memory;

    EmptyBuffers(NativeMemory memory) {
        this.memory = memory;
    }

    Object create(Class<?> type, long size, int usage) {
        return EmptyObject.of(type, Map.of(
                "size", EmptyObject.always(size),
                "usage", EmptyObject.always(usage),
                "map", (method, arguments) -> {
                    ByteBuffer contents = memory.allocateZeroed((long) arguments[1]);
                    return view(method.getReturnType(), size, usage, contents, () -> memory.free(contents));
                }));
    }

    Object createTransientMemory(Class<?> type) {
        EmptyObject.Answer mapped = (method, arguments) -> {
            long size = (long) arguments[0];
            return view(method.getReturnType(), size, (int) arguments[2], memory.allocateForFrame(size), NOTHING);
        };
        EmptyObject.Answer uploaded = (method, arguments) ->
                slice(method.getReturnType(), totalSize((List<?>) arguments[0], (long) arguments[1]), (int) arguments[2]);
        EmptyObject.Answer uploadedSeparately = (method, arguments) ->
                sliceEach(method, (List<?>) arguments[0], (int) arguments[2]);
        return EmptyObject.of(type, Map.of(
                "allocateCpu", (method, arguments) -> memory.allocateForFrame((long) arguments[0]),
                "allocateStaging", mapped,
                "allocateGpuMapped", mapped,
                "allocateGpu", (method, arguments) ->
                        slice(method.getReturnType(), (long) arguments[0], (int) arguments[2]),
                "uploadStaging", uploaded,
                "uploadGpu", uploaded,
                "multiUploadStaging", uploadedSeparately,
                "multiUploadGpu", uploadedSeparately));
    }

    private Object view(Class<?> type, long size, int usage, ByteBuffer contents, Runnable onClose)
            throws ReflectiveOperationException {
        Object slice = slice(type.getRecordComponents()[0].getType(), size, usage);
        return Records.create(type, slice, contents, onClose);
    }

    private Object slice(Class<?> type, long size, int usage) throws ReflectiveOperationException {
        Object buffer = create(type.getRecordComponents()[0].getType(), size, usage);
        return Records.create(type, buffer, 0L, size);
    }

    private List<Object> sliceEach(Method method, List<?> contents, int usage) throws ReflectiveOperationException {
        Class<?> type = Records.elementOf(method);
        List<Object> slices = new ArrayList<>(contents.size());
        for (Object content : contents) {
            slices.add(slice(type, ((ByteBuffer) content).remaining(), usage));
        }

        return slices;
    }

    private static long totalSize(List<?> contents, long alignment) {
        long size = 0;
        for (Object content : contents) {
            size = Math.ceilDiv(size, alignment) * alignment + ((ByteBuffer) content).remaining();
        }

        return size;
    }
}
