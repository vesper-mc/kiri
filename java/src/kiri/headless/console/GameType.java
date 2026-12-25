package kiri.headless.console;

enum GameType {
    TITLE_SCREEN("net/minecraft/client/gui/screens/TitleScreen"),
    LOADING_SCREEN("net/minecraft/client/gui/screens/LevelLoadingScreen"),
    CONNECT_SCREEN("net/minecraft/client/gui/screens/ConnectScreen"),
    DISCONNECTED_SCREEN("net/minecraft/client/gui/screens/DisconnectedScreen"),
    RECONFIGURATION_SCREEN("net/minecraft/client/gui/screens/multiplayer/ServerReconfigScreen"),
    BLOCK_HIT("net/minecraft/world/phys/BlockHitResult");

    private final String internalName;

    GameType(String internalName) {
        this.internalName = internalName;
    }

    String internalName() {
        return internalName;
    }
}
