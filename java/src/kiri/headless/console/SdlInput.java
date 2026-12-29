package kiri.headless.console;

import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.function.Consumer;

final class SdlInput {
    private static final int KEY_DOWN = 0x300;
    private static final int KEY_UP = 0x301;
    private static final int TEXT_INPUT = 0x303;
    private static final int MOUSE_MOTION = 0x400;
    private static final int BUTTON_DOWN = 0x401;
    private static final int BUTTON_UP = 0x402;
    private static final int FIRST_MODIFIER_KEY = 224;
    private static final short[] MODIFIERS = {0x40, 0x1, 0x100, 0x400, 0x80, 0x2, 0x200, 0x800};

    private final GameAccess access;
    private final Object eventHandler;
    private final long windowHandle;
    private final int window;

    SdlInput(GameAccess access, Object minecraft) {
        Object gameWindow = access.use(GameMember.WINDOW, minecraft);
        this.access = access;
        this.eventHandler = access.use(GameMember.NEW_EVENT_HANDLER, minecraft, gameWindow);
        this.windowHandle = access.use(GameMember.WINDOW_HANDLE, gameWindow);
        this.window = access.use(GameMember.WINDOW_ID, windowHandle);
    }

    void key(int scancode, boolean isDown) {
        ByteBuffer keyboard = access.use(GameMember.KEYBOARD_STATE);
        keyboard.put(scancode, (byte) (isDown ? 1 : 0));
        short modifiers = updateModifiers(scancode, isDown);
        int symbol = access.use(GameMember.KEY_SYMBOL, scancode, modifiers, true);
        send(event -> access.use(GameMember.SET_KEY_EVENT, access.<Object>use(GameMember.KEY_EVENT, event),
                isDown ? KEY_DOWN : KEY_UP, 0L, window, 0, scancode, symbol, modifiers, (short) 0, isDown, false));
    }

    boolean isTextExpected() {
        return access.use(GameMember.IS_TEXT_INPUT_ACTIVE, windowHandle);
    }

    void text(String text) {
        byte[] encoded = text.getBytes(StandardCharsets.UTF_8);
        ByteBuffer terminated = ByteBuffer.allocateDirect(encoded.length + 1).put(0, encoded);
        send(event -> access.use(GameMember.SET_TEXT_EVENT, access.<Object>use(GameMember.TEXT_EVENT, event),
                TEXT_INPUT, 0L, window, terminated));
    }

    void button(int button, boolean isDown) {
        send(event -> access.use(GameMember.SET_BUTTON_EVENT, access.<Object>use(GameMember.BUTTON_EVENT, event),
                isDown ? BUTTON_DOWN : BUTTON_UP, 0L, window, 0, (byte) button, isDown, (byte) 1, 0F, 0F));
    }

    void move(float right, float down) {
        send(event -> access.use(GameMember.SET_MOTION_EVENT, access.<Object>use(GameMember.MOTION_EVENT, event),
                MOUSE_MOTION, 0L, window, 0, 0, 0F, 0F, right, down));
    }

    private short updateModifiers(int scancode, boolean isDown) {
        short modifiers = access.use(GameMember.MODIFIERS);
        int index = scancode - FIRST_MODIFIER_KEY;
        if (index < 0 || index >= MODIFIERS.length) {
            return modifiers;
        }

        short updated = (short) (isDown ? modifiers | MODIFIERS[index] : modifiers & ~MODIFIERS[index]);
        access.use(GameMember.SET_MODIFIERS, updated);
        return updated;
    }

    private void send(Consumer<Object> fill) {
        Object event = access.use(GameMember.NEW_EVENT);
        try {
            fill.accept(event);
            access.use(GameMember.PUSH_EVENT, event);
        } finally {
            access.use(GameMember.FREE_EVENT, event);
        }

        access.use(GameMember.HANDLE_EVENTS, eventHandler);
    }
}
