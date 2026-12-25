package kiri.headless;

import java.io.IOException;
import java.lang.instrument.Instrumentation;
import java.nio.file.Path;

import kiri.headless.console.Console;

public final class Agent {
    private static final String CONSOLE_SOCKET = "KIRI_CONSOLE_SOCKET";
    private static final int FAILURE_EXIT_CODE = 1;

    private Agent() {}

    public static void premain(String mode, Instrumentation instrumentation) {
        instrumentation.addTransformer(new GamePatcher(switch (mode) {
            case "offscreen" -> GamePatches.withoutWindow();
            case "full-rate" -> GamePatches.withoutRenderingAtFullRate();
            default -> GamePatches.withoutRendering();
        }));
        String socket = System.getenv(CONSOLE_SOCKET);
        if (socket != null) {
            openConsole(Path.of(socket));
            instrumentation.addTransformer(new GamePatcher(ConsolePatches.all()));
        }
    }

    private static void openConsole(Path socket) {
        try {
            Console.open(socket);
        } catch (IOException exception) {
            stop("the console cannot be reached", exception);
        }
    }

    static void warn(String message) {
        System.err.println("kiri: " + message);
    }

    static void stop(String message, Throwable cause) {
        cause.printStackTrace();
        warn(message);
        Runtime.getRuntime().halt(FAILURE_EXIT_CODE);
    }
}
