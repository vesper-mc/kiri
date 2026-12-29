package kiri.headless.console;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

final class MinecraftGame implements Game {
    private static final String KEY_PREFIX = "key.";
    private static final String MOUSE = "MOUSE";
    private static final String BLOCK = "BLOCK";
    private static final int LONGEST_CHAT_MESSAGE = 256;
    private static final double DEGREES_PER_TURN = 0.15;
    private static final double FULL_CIRCLE = 360;

    private final GameAccess access;
    private final Object minecraft;
    private final SdlInput input;
    private final Map<String, Object> pressedKeys = new HashMap<>();
    private Object lastScreen;
    private boolean wasOnTitle;
    private boolean wasInWorld;

    MinecraftGame(Object minecraft) {
        this.access = new GameAccess(minecraft.getClass().getClassLoader());
        this.minecraft = minecraft;
        this.input = new SdlInput(access, minecraft);
    }

    @Override
    public List<Event> observe() {
        List<Event> events = new ArrayList<>();
        Object screen = screen();
        boolean isOnTitle = access.is(GameType.TITLE_SCREEN, screen) && overlay() == null;
        boolean isInWorld = isInWorld(screen);
        boolean isRefused = screen != lastScreen && access.is(GameType.DISCONNECTED_SCREEN, screen);
        if (screen != lastScreen) {
            events.add(Event.of(Event.SCREEN, "name", nameOf(screen)));
        }

        if (isOnTitle && !wasOnTitle) {
            events.add(Event.of(Event.TITLE));
        }

        if (isInWorld && !wasInWorld) {
            events.add(Event.of(Event.JOINED));
        }

        if (isRefused) {
            Object reason = access.use(GameMember.DISCONNECTION_REASON,
                    access.<Object>use(GameMember.DISCONNECTION, screen));
            events.add(Event.of(Event.DISCONNECTED, "reason", access.use(GameMember.TEXT, reason)));
        } else if (wasInWorld && !isInWorld) {
            events.add(Event.of(Event.DISCONNECTED));
        }

        lastScreen = screen;
        wasOnTitle = isOnTitle;
        wasInWorld = isInWorld;
        return events;
    }

    private boolean isInWorld(Object screen) {
        if (level() == null) {
            return wasInWorld && access.is(GameType.RECONFIGURATION_SCREEN, screen);
        }

        return wasInWorld || player() != null && !access.is(GameType.LOADING_SCREEN, screen);
    }

    @Override
    public void connect(String address) throws CommandException {
        if (level() != null) {
            throw new CommandException("already in a world");
        }

        if (overlay() != null || screen() == null) {
            throw new CommandException("the game is still starting");
        }

        if (access.is(GameType.CONNECT_SCREEN, screen())) {
            throw new CommandException("already connecting");
        }

        if (!access.<Boolean>use(GameMember.IS_VALID_ADDRESS, address)) {
            throw new CommandException("not an address: " + address);
        }

        Object server = access.use(
                GameMember.NEW_SERVER, address, address, access.<Object>use(GameMember.OTHER_SERVER));
        access.use(GameMember.CONNECT, screen(), minecraft, access.<Object>use(GameMember.PARSE_ADDRESS, address),
                server, false, null);
    }

    @Override
    public void disconnect() throws CommandException {
        requirePlayer();
        access.use(GameMember.LEAVE_WORLD, minecraft, access.<Object>use(GameMember.QUIT_MESSAGE));
    }

    @Override
    public void chat(String text) throws CommandException {
        requirePlayer();
        if (text.length() > LONGEST_CHAT_MESSAGE) {
            throw new CommandException("a message has at most " + LONGEST_CHAT_MESSAGE + " characters");
        }

        access.use(GameMember.SEND_CHAT, access.<Object>use(GameMember.CONNECTION, minecraft), text);
    }

    @Override
    public void command(String command) throws CommandException {
        requirePlayer();
        access.use(GameMember.SEND_COMMAND, access.<Object>use(GameMember.CONNECTION, minecraft),
                command.startsWith("/") ? command.substring(1) : command);
    }

    @Override
    public void respawn() throws CommandException {
        Object player = requirePlayer();
        if (!access.<Boolean>use(GameMember.IS_DEAD, player)) {
            throw new CommandException("the player is alive");
        }

        access.use(GameMember.RESPAWN, player);
    }

    @Override
    public void closeScreen() throws CommandException {
        Object screen = screen();
        if (screen == null) {
            throw new CommandException("no screen is open");
        }

        if (!access.<Boolean>use(GameMember.IS_SCREEN_CLOSABLE, screen)) {
            throw new CommandException(nameOf(screen) + " cannot be closed");
        }

        access.use(GameMember.CLOSE_SCREEN, screen);
    }

    @Override
    public void press(String name) throws CommandException {
        if (pressedKeys.containsKey(name)) {
            return;
        }

        Object key = findKey(name);
        send(key, true);
        pressedKeys.put(name, key);
    }

    @Override
    public boolean release(String name) {
        Object key = pressedKeys.remove(name);
        if (key != null) {
            send(key, false);
        }

        return key != null;
    }

    private Object findKey(String name) throws CommandException {
        Object prefixed = access.use(GameMember.KEY_MAPPING, KEY_PREFIX + name);
        Object mapping = prefixed == null ? access.use(GameMember.KEY_MAPPING, name) : prefixed;
        if (mapping == null) {
            return findPhysicalKey(name);
        }

        if (access.<Boolean>use(GameMember.IS_UNBOUND, mapping)) {
            throw new CommandException(name + " is not bound to a key");
        }

        return access.use(GameMember.KEY, access.<Object>use(GameMember.KEY_NAME, mapping));
    }

    private Object findPhysicalKey(String name) throws CommandException {
        try {
            return access.use(GameMember.KEY, name.startsWith(KEY_PREFIX) ? name : KEY_PREFIX + name);
        } catch (IllegalArgumentException _) {
            throw new CommandException("no key named " + name);
        }
    }

    private void send(Object key, boolean isDown) {
        int code = access.use(GameMember.KEY_CODE, key);
        if (access.use(GameMember.KEY_TYPE, key).toString().equals(MOUSE)) {
            input.button(code, isDown);
        } else {
            input.key(code, isDown);
        }
    }

    @Override
    public void type(String text) throws CommandException {
        if (!input.isTextExpected()) {
            throw new CommandException("no text field is selected");
        }

        input.text(text);
    }

    @Override
    public void turn(double yaw, double pitch) throws CommandException {
        Object player = requirePlayer();
        Object mouse = access.use(GameMember.MOUSE, minecraft);
        if (!access.<Boolean>use(GameMember.IS_MOUSE_GRABBED, mouse)) {
            throw new CommandException("the view cannot turn while a screen is open");
        }

        Object options = access.use(GameMember.OPTIONS, minecraft);
        double degreesPerPixel = degreesPerPixel(player, options);
        int right = (int) Math.round(yaw / degreesPerPixel);
        int down = (int) Math.round(pitch / degreesPerPixel);
        useUpIgnoredFirstMove();
        input.move(this.<Boolean>option(GameMember.IS_X_INVERTED, options) ? -right : right,
                this.<Boolean>option(GameMember.IS_Y_INVERTED, options) ? -down : down);
        access.use(GameMember.TURN_VIEW, mouse);
    }

    private void useUpIgnoredFirstMove() {
        input.move(0, 0);
    }

    private double degreesPerPixel(Object player, Object options) {
        double sensitivity = this.<Double>option(GameMember.SENSITIVITY, options) * 0.6 + 0.2;
        double precise = sensitivity * sensitivity * sensitivity * DEGREES_PER_TURN;
        boolean isScoping = access.<Boolean>use(GameMember.IS_SCOPING, player)
                && access.<Boolean>use(GameMember.IS_FIRST_PERSON, access.<Object>use(GameMember.CAMERA, options));
        return isScoping ? precise : precise * 8;
    }

    @Override
    public void look(double yaw, double pitch) throws CommandException {
        Object player = requirePlayer();
        double currentYaw = access.<Float>use(GameMember.YAW, player);
        double currentPitch = access.<Float>use(GameMember.PITCH, player);
        turn(Math.IEEEremainder(yaw - currentYaw, FULL_CIRCLE), pitch - currentPitch);
    }

    @Override
    public Map<String, Object> view() {
        Object player = player();
        Map<String, Object> view = new LinkedHashMap<>();
        view.put("yaw", access.use(GameMember.YAW, player));
        view.put("pitch", access.use(GameMember.PITCH, player));
        return view;
    }

    @Override
    public Map<String, Object> state() {
        Map<String, Object> state = new LinkedHashMap<>();
        state.put("screen", nameOf(screen()));
        Object player = player();
        state.put("inWorld", player != null);
        if (player != null) {
            state.put("position", List.<Object>of(access.use(GameMember.X, player), access.use(GameMember.Y, player),
                    access.use(GameMember.Z, player)));
            state.putAll(view());
            state.put("health", access.use(GameMember.HEALTH, player));
            state.put("targetBlock", targetBlock());
        }

        return state;
    }

    private List<Object> targetBlock() {
        Object target = access.use(GameMember.TARGET, minecraft);
        if (!access.is(GameType.BLOCK_HIT, target)
                || !access.use(GameMember.TARGET_TYPE, target).toString().equals(BLOCK)) {
            return null;
        }

        Object block = access.use(GameMember.TARGET_BLOCK, target);
        return List.of(access.use(GameMember.BLOCK_X, block), access.use(GameMember.BLOCK_Y, block),
                access.use(GameMember.BLOCK_Z, block));
    }

    @Override
    public void quit() {
        access.use(GameMember.STOP, minecraft);
    }

    String textOf(Object message) {
        return access.use(GameMember.TEXT, access.<Object>use(GameMember.CHAT_CONTENT, message));
    }

    private <T> T option(GameMember option, Object options) {
        return access.use(GameMember.OPTION_VALUE, access.<Object>use(option, options));
    }

    private Object requirePlayer() throws CommandException {
        Object player = player();
        if (player == null) {
            throw new CommandException("not in a world");
        }

        return player;
    }

    private Object level() {
        return access.use(GameMember.LEVEL, minecraft);
    }

    private Object player() {
        return access.use(GameMember.PLAYER, minecraft);
    }

    private Object screen() {
        return access.use(GameMember.SCREEN, access.<Object>use(GameMember.GUI, minecraft));
    }

    private Object overlay() {
        return access.use(GameMember.OVERLAY, access.<Object>use(GameMember.GUI, minecraft));
    }

    private static String nameOf(Object screen) {
        return screen == null ? null : screen.getClass().getSimpleName();
    }
}
