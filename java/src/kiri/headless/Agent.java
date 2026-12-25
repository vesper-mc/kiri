package kiri.headless;

import java.lang.instrument.Instrumentation;

public final class Agent {
    private static final String OFFSCREEN = "offscreen";
    private static final int UNSUPPORTED_EXIT_CODE = 1;

    private Agent() {}

    public static void premain(String arguments, Instrumentation instrumentation) {
        instrumentation.addTransformer(new GamePatcher(OFFSCREEN.equals(arguments)));
    }

    static void warn(String message) {
        System.err.println("kiri: " + message);
    }

    static void stopUnsupported(Throwable cause) {
        cause.printStackTrace();
        warn("this Minecraft version cannot run without rendering; try --headless offscreen");
        Runtime.getRuntime().halt(UNSUPPORTED_EXIT_CODE);
    }
}
