package kiri.headless;

import java.lang.reflect.InvocationHandler;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Proxy;
import java.util.Collection;
import java.util.List;
import java.util.Map;
import java.util.OptionalLong;
import java.util.concurrent.ConcurrentHashMap;

final class EmptyObject implements InvocationHandler {
    @FunctionalInterface
    interface Answer {
        Object to(Method method, Object[] arguments) throws ReflectiveOperationException;
    }

    private static final Object[] NO_ARGUMENTS = {};

    private final Map<String, Answer> answers;
    private final Map<Method, Object> children = new ConcurrentHashMap<>();
    private volatile boolean closed;

    private EmptyObject(Map<String, Answer> answers) {
        this.answers = answers;
    }

    static Object of(Class<?> type, Map<String, Answer> answers) {
        return Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] {type}, new EmptyObject(answers));
    }

    static Answer always(Object value) {
        return (method, arguments) -> value;
    }

    @Override
    public Object invoke(Object self, Method method, Object[] given) throws Throwable {
        Object[] arguments = given == null ? NO_ARGUMENTS : given;
        if (method.getDeclaringClass() == Object.class) {
            return identity(self, method, arguments);
        }

        if (method.isDefault()) {
            return InvocationHandler.invokeDefault(self, method, given);
        }

        Answer answer = answers.get(method.getName());
        if (answer == null) {
            return emptyAnswer(method, arguments);
        }

        try {
            return answer.to(method, arguments);
        } catch (InvocationTargetException exception) {
            throw exception.getCause();
        }
    }

    private static Object identity(Object self, Method method, Object[] arguments) {
        return switch (method.getName()) {
            case "equals" -> self == arguments[0];
            case "hashCode" -> System.identityHashCode(self);
            default -> "empty " + self.getClass().getInterfaces()[0].getSimpleName();
        };
    }

    private Object emptyAnswer(Method method, Object[] arguments) {
        for (Object argument : arguments) {
            if (argument instanceof Runnable callback) {
                callback.run();
            }
        }

        switch (method.getName()) {
            case "close" -> closed = true;
            case "isClosed" -> {
                return closed;
            }
            case "awaitCompletion" -> {
                return true;
            }
            default -> {}
        }

        Class<?> type = method.getReturnType();
        if (type == OptionalLong.class) {
            return OptionalLong.of(0);
        }

        if (type.isAssignableFrom(List.class) && Collection.class.isAssignableFrom(type)) {
            return everyChoice(method);
        }

        if (type.isInterface()) {
            return arguments.length == 0
                    ? children.computeIfAbsent(method, key -> of(type, Map.of()))
                    : of(type, Map.of());
        }

        return zero(type);
    }

    private static List<?> everyChoice(Method method) {
        return method.getGenericReturnType() instanceof ParameterizedType collection
                        && collection.getActualTypeArguments()[0] instanceof Class<?> element
                        && element.isEnum()
                ? List.of(element.getEnumConstants())
                : List.of();
    }

    private static Object zero(Class<?> type) {
        if (type == boolean.class) {
            return false;
        }

        if (type == int.class) {
            return 0;
        }

        if (type == long.class) {
            return 0L;
        }

        if (type == float.class) {
            return 0F;
        }

        if (type == double.class) {
            return 0D;
        }

        return type == String.class ? "" : null;
    }
}
