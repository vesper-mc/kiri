package kiri.headless.console;

import java.util.List;
import java.util.Map;

interface Game {
    List<Event> observe();

    void connect(String address) throws CommandException;

    void disconnect() throws CommandException;

    void chat(String text) throws CommandException;

    void command(String command) throws CommandException;

    void respawn() throws CommandException;

    void closeScreen() throws CommandException;

    void press(String key) throws CommandException;

    boolean release(String key);

    void type(String text) throws CommandException;

    void turn(double yaw, double pitch) throws CommandException;

    void look(double yaw, double pitch) throws CommandException;

    Map<String, Object> view();

    Map<String, Object> state();

    void quit();
}
