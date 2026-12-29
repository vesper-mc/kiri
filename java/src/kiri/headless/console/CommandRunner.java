package kiri.headless.console;

import java.util.ArrayDeque;
import java.util.Deque;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Queue;
import java.util.Set;
import java.util.concurrent.ConcurrentLinkedQueue;
import java.util.function.Consumer;

final class CommandRunner {
    private static final long FOREVER = Long.MAX_VALUE;

    private record Wait(int id, String event, long until) {}

    private final Queue<List<Command>> received = new ConcurrentLinkedQueue<>();
    private final Deque<Command> pending = new ArrayDeque<>();
    private final Set<String> recentEvents = new HashSet<>();
    private final Map<String, Long> releases = new HashMap<>();
    private final Consumer<String> output;
    private long tick;
    private int lastId;
    private Wait wait;

    CommandRunner(Consumer<String> output) {
        this.output = output;
    }

    void receive(String line) {
        received.add(Command.parseLine(line));
    }

    void report(Event event) {
        recentEvents.add(event.name());
        Map<String, Object> message = new LinkedHashMap<>();
        message.put("event", event.name());
        message.put("tick", tick);
        message.putAll(event.details());
        output.accept(Json.of(message));
    }

    void tick(Game game) {
        tick++;
        game.observe().forEach(this::report);
        releaseTapped(game);
        for (List<Command> line = received.poll(); line != null; line = received.poll()) {
            pending.addAll(line);
        }

        while (isWaitOver() && !pending.isEmpty()) {
            start(game, pending.remove());
        }
    }

    private void releaseTapped(Game game) {
        releases.entrySet().removeIf(release -> {
            boolean isDue = release.getValue() <= tick;
            if (isDue) {
                game.release(release.getKey());
            }

            return isDue;
        });
    }

    private boolean isWaitOver() {
        if (wait == null) {
            return true;
        }

        if (wait.event() != null && recentEvents.remove(wait.event())) {
            succeed(wait.id(), Map.of());
        } else if (tick < wait.until()) {
            return false;
        } else if (wait.event() == null) {
            succeed(wait.id(), Map.of());
        } else {
            fail(wait.id(), "no " + wait.event() + " in time");
        }

        wait = null;
        return true;
    }

    private void start(Game game, Command command) {
        int id = ++lastId;
        try {
            if (command.name().equals("wait")) {
                wait = parseWait(id, command);
            } else {
                succeed(id, run(game, command));
            }
        } catch (CommandException exception) {
            fail(id, exception.getMessage());
        } catch (RuntimeException | LinkageError exception) {
            fail(id, exception.toString());
        }
    }

    private Wait parseWait(int id, Command command) throws CommandException {
        String[] words = command.words(1, 2, "<ticks> or wait <event> [ticks]");
        if (!Event.NAMES.contains(words[0])) {
            if (words.length > 1 || !Character.isDigit(words[0].charAt(0))) {
                throw new CommandException("no event named " + words[0]);
            }

            return new Wait(id, null, tick + ticks(words[0]));
        }

        return new Wait(id, words[0], words.length == 1 ? FOREVER : tick + ticks(words[1]));
    }

    private Map<String, Object> run(Game game, Command command) throws CommandException {
        if (command.name().equals("state")) {
            command.withoutArgument();
            return game.state();
        }

        recentEvents.clear();
        switch (command.name()) {
            case "connect" -> game.connect(command.words(1, 1, "<address>")[0]);
            case "disconnect" -> {
                command.withoutArgument();
                game.disconnect();
            }
            case "chat" -> game.chat(command.required("a message"));
            case "command" -> game.command(command.required("a command"));
            case "respawn" -> {
                command.withoutArgument();
                game.respawn();
            }
            case "close" -> {
                command.withoutArgument();
                game.closeScreen();
            }
            case "press" -> press(game, command);
            case "release" -> release(game, command);
            case "tap" -> tap(game, command);
            case "type" -> game.type(command.required("a text"));
            case "turn" -> {
                String[] angles = command.words(2, 2, "<yaw> <pitch>");
                game.turn(angle(angles[0]), angle(angles[1]));
                return game.view();
            }
            case "look" -> {
                String[] angles = command.words(2, 2, "<yaw> <pitch>");
                game.look(angle(angles[0]), angle(angles[1]));
                return game.view();
            }
            case "quit" -> {
                command.withoutArgument();
                game.quit();
            }
            default -> throw new CommandException("no command named " + command.name());
        }

        return Map.of();
    }

    private void press(Game game, Command command) throws CommandException {
        String key = command.words(1, 1, "<key>")[0];
        game.press(key);
        releases.remove(key);
    }

    private void release(Game game, Command command) throws CommandException {
        String key = command.words(1, 1, "<key>")[0];
        releases.remove(key);
        if (!game.release(key)) {
            throw new CommandException(key + " is not pressed");
        }
    }

    private void tap(Game game, Command command) throws CommandException {
        String[] words = command.words(1, 2, "<key> [ticks]");
        long duration = words.length == 1 ? 1 : ticks(words[1]);
        game.press(words[0]);
        releases.put(words[0], tick + duration);
    }

    private static long ticks(String text) throws CommandException {
        try {
            int ticks = Integer.parseInt(text);
            if (ticks > 0) {
                return ticks;
            }
        } catch (NumberFormatException _) {
        }

        throw new CommandException("not a number of ticks: " + text);
    }

    private static double angle(String text) throws CommandException {
        try {
            double angle = Double.parseDouble(text);
            if (Double.isFinite(angle)) {
                return angle;
            }
        } catch (NumberFormatException _) {
        }

        throw new CommandException("not an angle: " + text);
    }

    private void succeed(int id, Map<String, Object> result) {
        answer(id, true, result);
    }

    private void fail(int id, String message) {
        answer(id, false, Map.of("error", message));
    }

    private void answer(int id, boolean isOk, Map<String, Object> details) {
        Map<String, Object> message = new LinkedHashMap<>();
        message.put("id", id);
        message.put("ok", isOk);
        message.put("tick", tick);
        message.putAll(details);
        output.accept(Json.of(message));
    }
}
