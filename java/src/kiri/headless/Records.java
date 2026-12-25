package kiri.headless;

import java.lang.reflect.Method;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.RecordComponent;
import java.util.Arrays;

final class Records {
    private Records() {}

    static Object create(Class<?> type, Object... values) throws ReflectiveOperationException {
        Class<?>[] components = Arrays.stream(type.getRecordComponents())
                .map(RecordComponent::getType)
                .toArray(Class<?>[]::new);
        return type.getConstructor(components).newInstance(values);
    }

    static Class<?> elementOf(Method method) {
        ParameterizedType list = (ParameterizedType) method.getGenericReturnType();
        return (Class<?>) list.getActualTypeArguments()[0];
    }
}
