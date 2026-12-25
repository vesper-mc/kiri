package kiri.headless;

import java.lang.reflect.Method;
import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.List;

final class NativeMemory {
    private static final String MEMORY_UTIL = "org.lwjgl.system.MemoryUtil";

    private final Method allocate;
    private final Method allocateZeroed;
    private final Method free;
    private List<ByteBuffer> currentFrame = new ArrayList<>();
    private List<ByteBuffer> previousFrame = new ArrayList<>();

    NativeMemory(ClassLoader game) throws ReflectiveOperationException {
        Class<?> memoryUtil = game.loadClass(MEMORY_UTIL);
        allocate = memoryUtil.getMethod("memAlloc", int.class);
        allocateZeroed = memoryUtil.getMethod("memCalloc", int.class);
        free = memoryUtil.getMethod("memFree", Buffer.class);
    }

    ByteBuffer allocateZeroed(long size) throws ReflectiveOperationException {
        return allocate(allocateZeroed, size);
    }

    synchronized ByteBuffer allocateForFrame(long size) throws ReflectiveOperationException {
        ByteBuffer contents = allocate(allocate, size);
        currentFrame.add(contents);
        return contents.duplicate().order(ByteOrder.nativeOrder());
    }

    synchronized void endFrame() {
        previousFrame.forEach(this::free);
        previousFrame.clear();
        List<ByteBuffer> freed = previousFrame;
        previousFrame = currentFrame;
        currentFrame = freed;
    }

    void free(ByteBuffer contents) {
        try {
            free.invoke(null, contents);
        } catch (ReflectiveOperationException exception) {
            throw new IllegalStateException(exception);
        }
    }

    private static ByteBuffer allocate(Method allocator, long size) throws ReflectiveOperationException {
        int capacity = Math.toIntExact(Math.max(1, size));
        return ((ByteBuffer) allocator.invoke(null, capacity)).limit(Math.toIntExact(size));
    }
}
