package kiri.headless.console;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

public final class ConsoleTest {
    private final List<String> output = new ArrayList<>();
    private final CommandRunner runner = new CommandRunner(output::add);
    private final FakeGame game = new FakeGame();

    private ConsoleTest() {}

    public static void main(String[] arguments) {
        Map<String, Runnable> tests = new LinkedHashMap<>();
        tests.put("answers in order with the tick", () -> new ConsoleTest().answersInOrderWithTheTick());
        tests.put("commands of one line share a tick", () -> new ConsoleTest().commandsOfOneLineShareATick());
        tests.put("chat keeps separators", () -> new ConsoleTest().chatKeepsSeparators());
        tests.put("typed text keeps separators", () -> new ConsoleTest().typedTextKeepsSeparators());
        tests.put("a tap ends after its ticks", () -> new ConsoleTest().aTapEndsAfterItsTicks());
        tests.put("a press outlives an earlier tap", () -> new ConsoleTest().aPressOutlivesAnEarlierTap());
        tests.put("waiting for ticks delays later commands", () -> new ConsoleTest().waitingForTicksDelaysLaterCommands());
        tests.put("waiting sees an event that already came", () -> new ConsoleTest().waitingSeesAnEventThatAlreadyCame());
        tests.put("waiting ignores events before the last command", () -> new ConsoleTest().waitingIgnoresOlderEvents());
        tests.put("waiting gives up", () -> new ConsoleTest().waitingGivesUp());
        tests.put("mistakes are answered", () -> new ConsoleTest().mistakesAreAnswered());
        tests.put("a failing game does not stop the console", () -> new ConsoleTest().aFailingGameDoesNotStopTheConsole());
        tests.put("json escapes text", ConsoleTest::jsonEscapesText);
        tests.forEach((name, test) -> {
            test.run();
            System.out.println("ok      " + name);
        });
    }

    private void answersInOrderWithTheTick() {
        tick();
        runner.receive("press jump");
        runner.receive("look 90 -10.5");
        tick();
        expect(output, "{\"id\":1,\"ok\":true,\"tick\":2}", "{\"id\":2,\"ok\":true,\"tick\":2,\"yaw\":90.0,\"pitch\":-10.5}");
        expect(game.calls, "press jump", "look 90.0 -10.5");
    }

    private void commandsOfOneLineShareATick() {
        runner.receive("press sneak; press use;; release sneak ;");
        tick();
        expect(game.calls, "press sneak", "press use", "release sneak");
        expect(output, "{\"id\":1,\"ok\":true,\"tick\":1}", "{\"id\":2,\"ok\":true,\"tick\":1}",
                "{\"id\":3,\"ok\":true,\"tick\":1}");
    }

    private void chatKeepsSeparators() {
        runner.receive("close; chat one;  two");
        tick();
        expect(game.calls, "close", "chat one;  two");
    }

    private void typedTextKeepsSeparators() {
        runner.receive("tap keyboard.enter; type one;  two");
        tick();
        expect(game.calls, "press keyboard.enter", "type one;  two");
    }

    private void aTapEndsAfterItsTicks() {
        runner.receive("tap attack 2; tap use");
        tick();
        expect(game.calls, "press attack", "press use");
        tick();
        expect(game.calls, "press attack", "press use", "release use");
        tick();
        expect(game.calls, "press attack", "press use", "release use", "release attack");
    }

    private void aPressOutlivesAnEarlierTap() {
        runner.receive("tap attack; press attack");
        tick();
        tick();
        expect(game.calls, "press attack", "press attack");
    }

    private void waitingForTicksDelaysLaterCommands() {
        runner.receive("wait 2; press jump");
        tick();
        tick();
        expect(output);
        tick();
        expect(output, "{\"id\":1,\"ok\":true,\"tick\":3}", "{\"id\":2,\"ok\":true,\"tick\":3}");
    }

    private void waitingSeesAnEventThatAlreadyCame() {
        runner.receive("connect localhost");
        tick();
        game.events.add(Event.of(Event.JOINED));
        tick();
        runner.receive("state; wait joined; wait joined 1");
        tick();
        tick();
        expect(output.subList(1, output.size()), "{\"event\":\"joined\",\"tick\":2}", "{\"id\":2,\"ok\":true,\"tick\":3}",
                "{\"id\":3,\"ok\":true,\"tick\":3}", "{\"id\":4,\"ok\":false,\"tick\":4,\"error\":\"no joined in time\"}");
    }

    private void waitingIgnoresOlderEvents() {
        game.events.add(Event.of(Event.DIED));
        runner.receive("respawn; wait died");
        tick();
        tick();
        expect(output, "{\"event\":\"died\",\"tick\":1}", "{\"id\":1,\"ok\":true,\"tick\":1}");
        game.events.add(Event.of(Event.DIED));
        tick();
        expect(output.subList(3, 4), "{\"id\":2,\"ok\":true,\"tick\":3}");
    }

    private void waitingGivesUp() {
        runner.receive("wait title 2; close");
        tick();
        tick();
        tick();
        expect(output, "{\"id\":1,\"ok\":false,\"tick\":3,\"error\":\"no title in time\"}",
                "{\"id\":2,\"ok\":true,\"tick\":3}");
    }

    private void mistakesAreAnswered() {
        List<String> mistakes = List.of("jump", "press", "press a b", "release attack", "tap use 0", "tap use soon",
                "turn 1", "turn left NaN", "wait", "wait lunch", "wait 0", "wait 5 5", "wait title -1", "connect", "connect a b",
                "chat", "type", "close now");
        mistakes.forEach(runner::receive);
        tick();
        expect(game.calls);
        expect(output.stream().map(line -> line.contains("\"ok\":false") && line.contains("\"error\":\"")).toList(),
                mistakes.stream().map(_ -> true).toArray());
    }

    private void aFailingGameDoesNotStopTheConsole() {
        runner.receive("quit");
        runner.receive("close");
        tick();
        expect(output, "{\"id\":1,\"ok\":false,\"tick\":1,\"error\":\"java.lang.IllegalStateException: broken\"}",
                "{\"id\":2,\"ok\":true,\"tick\":1}");
    }

    private static void jsonEscapesText() {
        Map<String, Object> values = new LinkedHashMap<>();
        values.put("text", "a \"b\" \\ \n\t\u00e9\uD83D\uDE00");
        values.put("nothing", null);
        values.put("list", Arrays.asList(1, 2.5F, true, null, Double.NaN));
        expect(List.of(Json.of(values)), "{\"text\":\"a \\\"b\\\" \\\\ \\n\\u0009\u00e9\\ud83d\\ude00\",\"nothing\":null,"
                + "\"list\":[1,2.5,true,null,null]}");
    }

    private void tick() {
        runner.tick(game);
    }

    private static void expect(List<?> actual, Object... expected) {
        if (!actual.equals(List.of(expected))) {
            throw new AssertionError("expected " + List.of(expected) + "\n but was " + actual);
        }
    }
}
