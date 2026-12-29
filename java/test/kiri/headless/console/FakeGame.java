package kiri.headless.console;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

final class FakeGame implements Game {
    final List<String> calls = new ArrayList<>();
    final List<Event> events = new ArrayList<>();
    private final Set<String> pressedKeys = new HashSet<>();
    private double yaw;
    private double pitch;

    @Override
    public List<Event> observe() {
        List<Event> observed = List.copyOf(events);
        events.clear();
        return observed;
    }

    @Override
    public void connect(String address) {
        calls.add("connect " + address);
    }

    @Override
    public void disconnect() {
        calls.add("disconnect");
    }

    @Override
    public void chat(String text) {
        calls.add("chat " + text);
    }

    @Override
    public void command(String command) {
        calls.add("command " + command);
    }

    @Override
    public void respawn() {
        calls.add("respawn");
    }

    @Override
    public void closeScreen() {
        calls.add("close");
    }

    @Override
    public void press(String key) {
        calls.add("press " + key);
        pressedKeys.add(key);
    }

    @Override
    public boolean release(String key) {
        boolean wasPressed = pressedKeys.remove(key);
        if (wasPressed) {
            calls.add("release " + key);
        }

        return wasPressed;
    }

    @Override
    public void type(String text) {
        calls.add("type " + text);
    }

    @Override
    public void turn(double yaw, double pitch) {
        look(this.yaw + yaw, this.pitch + pitch);
    }

    @Override
    public void look(double yaw, double pitch) {
        calls.add("look " + yaw + " " + pitch);
        this.yaw = yaw;
        this.pitch = pitch;
    }

    @Override
    public Map<String, Object> view() {
        Map<String, Object> view = new LinkedHashMap<>();
        view.put("yaw", yaw);
        view.put("pitch", pitch);
        return view;
    }

    @Override
    public Map<String, Object> state() {
        return Map.of();
    }

    @Override
    public void quit() {
        throw new IllegalStateException("broken");
    }
}
