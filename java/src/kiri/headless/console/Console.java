package kiri.headless.console;

import java.io.IOException;
import java.lang.ref.WeakReference;
import java.nio.file.Path;

public final class Console {
    private static CommandRunner runner;
    private static MinecraftGame game;
    private static WeakReference<Object> lastDeadPlayer = new WeakReference<>(null);

    private Console() {}

    public static void open(Path socket) throws IOException {
        Connection connection = Connection.open(socket);
        runner = new CommandRunner(connection::send);
        connection.start(runner::receive);
    }

    public static void tick(Object minecraft) {
        if (game == null) {
            game = new MinecraftGame(minecraft);
        }

        runner.tick(game);
    }

    public static void chat(Object message) {
        if (game != null) {
            runner.report(Event.of(Event.CHAT, "text", game.textOf(message)));
        }
    }

    public static void death(Object player) {
        if (!lastDeadPlayer.refersTo(player)) {
            lastDeadPlayer = new WeakReference<>(player);
            runner.report(Event.of(Event.DIED));
        }
    }
}
