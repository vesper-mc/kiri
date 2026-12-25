package kiri.headless.console;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.UnixDomainSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.Channels;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.function.Consumer;

final class Connection {
    private final SocketChannel channel;
    private final BlockingQueue<String> outgoing = new LinkedBlockingQueue<>();

    private Connection(SocketChannel channel) {
        this.channel = channel;
    }

    static Connection open(Path socket) throws IOException {
        return new Connection(SocketChannel.open(UnixDomainSocketAddress.of(socket)));
    }

    void start(Consumer<String> receiver) {
        Thread.ofPlatform().daemon().name("kiri console input").start(() -> receive(receiver));
        Thread.ofPlatform().daemon().name("kiri console output").start(this::sendAll);
    }

    void send(String line) {
        outgoing.add(line);
    }

    private void receive(Consumer<String> receiver) {
        BufferedReader reader =
                new BufferedReader(new InputStreamReader(Channels.newInputStream(channel), StandardCharsets.UTF_8));
        try {
            for (String line = reader.readLine(); line != null; line = reader.readLine()) {
                receiver.accept(line);
            }
        } catch (IOException _) {
        }
    }

    private void sendAll() {
        try {
            while (true) {
                ByteBuffer line = StandardCharsets.UTF_8.encode(outgoing.take() + "\n");
                while (line.hasRemaining()) {
                    channel.write(line);
                }
            }
        } catch (IOException | InterruptedException _) {
        }
    }
}
