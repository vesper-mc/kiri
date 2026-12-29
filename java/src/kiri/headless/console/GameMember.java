package kiri.headless.console;

enum GameMember {
    GUI("net/minecraft/client/Minecraft", "gui", "Lnet/minecraft/client/gui/Gui;"),
    LEVEL("net/minecraft/client/Minecraft", "level", "Lnet/minecraft/client/multiplayer/ClientLevel;"),
    PLAYER("net/minecraft/client/Minecraft", "player", "Lnet/minecraft/client/player/LocalPlayer;"),
    OPTIONS("net/minecraft/client/Minecraft", "options", "Lnet/minecraft/client/Options;"),
    MOUSE("net/minecraft/client/Minecraft", "mouseHandler", "Lnet/minecraft/client/MouseHandler;"),
    TARGET("net/minecraft/client/Minecraft", "hitResult", "Lnet/minecraft/world/phys/HitResult;"),
    WINDOW("net/minecraft/client/Minecraft", "getWindow", "()Lcom/mojang/blaze3d/platform/Window;"),
    CONNECTION("net/minecraft/client/Minecraft", "getConnection",
            "()Lnet/minecraft/client/multiplayer/ClientPacketListener;"),
    LEAVE_WORLD("net/minecraft/client/Minecraft", "disconnectFromWorld", "(Lnet/minecraft/network/chat/Component;)V"),
    STOP("net/minecraft/client/Minecraft", "stop", "()V"),

    SCREEN("net/minecraft/client/gui/Gui", "screen", "()Lnet/minecraft/client/gui/screens/Screen;"),
    OVERLAY("net/minecraft/client/gui/Gui", "overlay", "()Lnet/minecraft/client/gui/screens/Overlay;"),
    CLOSE_SCREEN("net/minecraft/client/gui/screens/Screen", "onClose", "()V"),
    IS_SCREEN_CLOSABLE("net/minecraft/client/gui/screens/Screen", "shouldCloseOnEsc", "()Z"),
    DISCONNECTION("net/minecraft/client/gui/screens/DisconnectedScreen", "details",
            "Lnet/minecraft/network/DisconnectionDetails;"),
    DISCONNECTION_REASON("net/minecraft/network/DisconnectionDetails", "reason",
            "()Lnet/minecraft/network/chat/Component;"),
    TEXT("net/minecraft/network/chat/Component", "getString", "()Ljava/lang/String;"),
    CHAT_CONTENT("net/minecraft/client/multiplayer/chat/GuiMessage", "content",
            "()Lnet/minecraft/network/chat/Component;"),

    PARSE_ADDRESS("net/minecraft/client/multiplayer/resolver/ServerAddress", "parseString",
            "(Ljava/lang/String;)Lnet/minecraft/client/multiplayer/resolver/ServerAddress;"),
    IS_VALID_ADDRESS("net/minecraft/client/multiplayer/resolver/ServerAddress", "isValidAddress",
            "(Ljava/lang/String;)Z"),
    NEW_SERVER("net/minecraft/client/multiplayer/ServerData", "<init>",
            "(Ljava/lang/String;Ljava/lang/String;Lnet/minecraft/client/multiplayer/ServerData$Type;)V"),
    OTHER_SERVER("net/minecraft/client/multiplayer/ServerData$Type", "OTHER",
            "Lnet/minecraft/client/multiplayer/ServerData$Type;"),
    CONNECT("net/minecraft/client/gui/screens/ConnectScreen", "startConnecting",
            "(Lnet/minecraft/client/gui/screens/Screen;Lnet/minecraft/client/Minecraft;"
                    + "Lnet/minecraft/client/multiplayer/resolver/ServerAddress;"
                    + "Lnet/minecraft/client/multiplayer/ServerData;Z"
                    + "Lnet/minecraft/client/multiplayer/TransferState;)V"),
    QUIT_MESSAGE("net/minecraft/client/multiplayer/ClientLevel", "DEFAULT_QUIT_MESSAGE",
            "Lnet/minecraft/network/chat/Component;"),
    SEND_CHAT("net/minecraft/client/multiplayer/ClientPacketListener", "sendChat", "(Ljava/lang/String;)V"),
    SEND_COMMAND("net/minecraft/client/multiplayer/ClientPacketListener", "sendCommand", "(Ljava/lang/String;)V"),

    RESPAWN("net/minecraft/client/player/LocalPlayer", "respawn", "()V"),
    IS_SCOPING("net/minecraft/client/player/LocalPlayer", "isScoping", "()Z"),
    IS_DEAD("net/minecraft/world/entity/LivingEntity", "isDeadOrDying", "()Z"),
    HEALTH("net/minecraft/world/entity/LivingEntity", "getHealth", "()F"),
    X("net/minecraft/world/entity/Entity", "getX", "()D"),
    Y("net/minecraft/world/entity/Entity", "getY", "()D"),
    Z("net/minecraft/world/entity/Entity", "getZ", "()D"),
    YAW("net/minecraft/world/entity/Entity", "getYRot", "()F"),
    PITCH("net/minecraft/world/entity/Entity", "getXRot", "()F"),
    TARGET_TYPE("net/minecraft/world/phys/HitResult", "getType", "()Lnet/minecraft/world/phys/HitResult$Type;"),
    TARGET_BLOCK("net/minecraft/world/phys/BlockHitResult", "getBlockPos", "()Lnet/minecraft/core/BlockPos;"),
    BLOCK_X("net/minecraft/core/Vec3i", "getX", "()I"),
    BLOCK_Y("net/minecraft/core/Vec3i", "getY", "()I"),
    BLOCK_Z("net/minecraft/core/Vec3i", "getZ", "()I"),

    KEY_MAPPING("net/minecraft/client/KeyMapping", "get", "(Ljava/lang/String;)Lnet/minecraft/client/KeyMapping;"),
    KEY_NAME("net/minecraft/client/KeyMapping", "saveString", "()Ljava/lang/String;"),
    IS_UNBOUND("net/minecraft/client/KeyMapping", "isUnbound", "()Z"),
    KEY("com/mojang/blaze3d/platform/InputConstants", "getKey",
            "(Ljava/lang/String;)Lcom/mojang/blaze3d/platform/InputConstants$Key;"),
    KEY_TYPE("com/mojang/blaze3d/platform/InputConstants$Key", "getType",
            "()Lcom/mojang/blaze3d/platform/InputConstants$Type;"),
    KEY_CODE("com/mojang/blaze3d/platform/InputConstants$Key", "getValue", "()I"),
    IS_MOUSE_GRABBED("net/minecraft/client/MouseHandler", "isMouseGrabbed", "()Z"),
    TURN_VIEW("net/minecraft/client/MouseHandler", "handleAccumulatedMovement", "()V"),
    SENSITIVITY("net/minecraft/client/Options", "sensitivity", "()Lnet/minecraft/client/OptionInstance;"),
    IS_X_INVERTED("net/minecraft/client/Options", "invertMouseX", "()Lnet/minecraft/client/OptionInstance;"),
    IS_Y_INVERTED("net/minecraft/client/Options", "invertMouseY", "()Lnet/minecraft/client/OptionInstance;"),
    OPTION_VALUE("net/minecraft/client/OptionInstance", "get", "()Ljava/lang/Object;"),
    CAMERA("net/minecraft/client/Options", "getCameraType", "()Lnet/minecraft/client/CameraType;"),
    IS_FIRST_PERSON("net/minecraft/client/CameraType", "isFirstPerson", "()Z"),

    WINDOW_HANDLE("com/mojang/blaze3d/platform/Window", "handle", "()J"),
    NEW_EVENT_HANDLER("com/mojang/blaze3d/platform/SDLEventHandler", "<init>",
            "(Lnet/minecraft/client/Minecraft;Lcom/mojang/blaze3d/platform/Window;)V"),
    HANDLE_EVENTS("com/mojang/blaze3d/platform/SDLEventHandler", "pollEvents", "()V"),

    WINDOW_ID("org/lwjgl/sdl/SDLVideo", "SDL_GetWindowID", "(J)I"),
    IS_TEXT_INPUT_ACTIVE("org/lwjgl/sdl/SDLKeyboard", "SDL_TextInputActive", "(J)Z"),
    KEYBOARD_STATE("org/lwjgl/sdl/SDLKeyboard", "SDL_GetKeyboardState", "()Ljava/nio/ByteBuffer;"),
    MODIFIERS("org/lwjgl/sdl/SDLKeyboard", "SDL_GetModState", "()S"),
    SET_MODIFIERS("org/lwjgl/sdl/SDLKeyboard", "SDL_SetModState", "(S)V"),
    KEY_SYMBOL("org/lwjgl/sdl/SDLKeyboard", "SDL_GetKeyFromScancode", "(ISZ)I"),
    PUSH_EVENT("org/lwjgl/sdl/SDLEvents", "SDL_PushEvent", "(Lorg/lwjgl/sdl/SDL_Event;)Z"),
    NEW_EVENT("org/lwjgl/sdl/SDL_Event", "calloc", "()Lorg/lwjgl/sdl/SDL_Event;"),
    FREE_EVENT("org/lwjgl/sdl/SDL_Event", "free", "()V"),
    KEY_EVENT("org/lwjgl/sdl/SDL_Event", "key", "()Lorg/lwjgl/sdl/SDL_KeyboardEvent;"),
    SET_KEY_EVENT("org/lwjgl/sdl/SDL_KeyboardEvent", "set",
            "(IJIIIISSZZ)Lorg/lwjgl/sdl/SDL_KeyboardEvent;"),
    TEXT_EVENT("org/lwjgl/sdl/SDL_Event", "text", "()Lorg/lwjgl/sdl/SDL_TextInputEvent;"),
    SET_TEXT_EVENT("org/lwjgl/sdl/SDL_TextInputEvent", "set",
            "(IJILjava/nio/ByteBuffer;)Lorg/lwjgl/sdl/SDL_TextInputEvent;"),
    BUTTON_EVENT("org/lwjgl/sdl/SDL_Event", "button", "()Lorg/lwjgl/sdl/SDL_MouseButtonEvent;"),
    SET_BUTTON_EVENT("org/lwjgl/sdl/SDL_MouseButtonEvent", "set",
            "(IJIIBZBFF)Lorg/lwjgl/sdl/SDL_MouseButtonEvent;"),
    MOTION_EVENT("org/lwjgl/sdl/SDL_Event", "motion", "()Lorg/lwjgl/sdl/SDL_MouseMotionEvent;"),
    SET_MOTION_EVENT("org/lwjgl/sdl/SDL_MouseMotionEvent", "set",
            "(IJIIIFFFF)Lorg/lwjgl/sdl/SDL_MouseMotionEvent;");

    private final String owner;
    private final String memberName;
    private final String descriptor;

    GameMember(String owner, String memberName, String descriptor) {
        this.owner = owner;
        this.memberName = memberName;
        this.descriptor = descriptor;
    }

    String owner() {
        return owner;
    }

    String memberName() {
        return memberName;
    }

    String descriptor() {
        return descriptor;
    }

    boolean isField() {
        return !descriptor.startsWith("(");
    }

    boolean isConstructor() {
        return memberName.equals("<init>");
    }
}
