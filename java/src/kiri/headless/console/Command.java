package kiri.headless.console;

import java.util.ArrayList;
import java.util.List;
import java.util.Set;

record Command(String name, String argument) {
    private static final char SEPARATOR = ';';
    private static final Set<String> WITH_FREE_TEXT = Set.of("chat", "command", "type");

    static List<Command> parseLine(String line) {
        List<Command> commands = new ArrayList<>();
        String rest = line.strip();
        while (!rest.isEmpty()) {
            boolean isFreeText = WITH_FREE_TEXT.contains(parse(rest).name());
            int end = isFreeText ? -1 : rest.indexOf(SEPARATOR);
            String current = end < 0 ? rest : rest.substring(0, end).strip();
            rest = end < 0 ? "" : rest.substring(end + 1).strip();
            if (!current.isEmpty()) {
                commands.add(parse(current));
            }
        }

        return commands;
    }

    private static Command parse(String text) {
        String[] parts = text.split("\\s+", 2);
        return new Command(parts[0], parts.length == 1 ? "" : parts[1]);
    }

    String required(String description) throws CommandException {
        if (argument.isEmpty()) {
            throw new CommandException(name + " needs " + description);
        }

        return argument;
    }

    void withoutArgument() throws CommandException {
        if (!argument.isEmpty()) {
            throw new CommandException(name + " takes no arguments");
        }
    }

    String[] words(int least, int most, String usage) throws CommandException {
        String[] words = argument.isEmpty() ? new String[0] : argument.split("\\s+");
        if (words.length < least || words.length > most) {
            throw new CommandException("usage: " + name + " " + usage);
        }

        return words;
    }
}
