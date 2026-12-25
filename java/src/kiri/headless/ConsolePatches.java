package kiri.headless;

import java.util.Map;

import kiri.headless.console.Console;

final class ConsolePatches {
    private static final int THIS = 0;
    private static final int FIRST_ARGUMENT = 1;

    private static final Map<String, GamePatch> ALL = Map.of(
            "net/minecraft/client/Minecraft", hook("tick", "tick", THIS),
            "net/minecraft/client/gui/components/ChatComponent", hook("logChatMessage", "chat", FIRST_ARGUMENT),
            "net/minecraft/client/player/LocalPlayer", hook("shouldShowDeathScreen", "death", THIS));

    private ConsolePatches() {}

    static Map<String, GamePatch> all() {
        return ALL;
    }

    private static GamePatch hook(String gameMethod, String consoleMethod, int argument) {
        return GamePatch.required("the console does not work with this Minecraft version", (classes, model) ->
                Edits.prepend(model, gameMethod, code -> Edits.callAgent(
                        code, Console.class, consoleMethod, Object.class, value -> value.aload(argument)).pop()));
    }
}
