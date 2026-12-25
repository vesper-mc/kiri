package kiri.headless.console;

import java.util.Collections;
import java.util.Map;
import java.util.Set;

record Event(String name, Map<String, Object> details) {
    static final String TITLE = "title";
    static final String JOINED = "joined";
    static final String SCREEN = "screen";
    static final String DIED = "died";
    static final String DISCONNECTED = "disconnected";
    static final String CHAT = "chat";
    static final Set<String> NAMES = Set.of(TITLE, JOINED, SCREEN, DIED, DISCONNECTED, CHAT);

    static Event of(String name) {
        return new Event(name, Map.of());
    }

    static Event of(String name, String detail, Object value) {
        return new Event(name, Collections.singletonMap(detail, value));
    }
}
