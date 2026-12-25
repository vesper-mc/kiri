use std::{
    future,
    io::{self, BufRead, Write},
    thread,
};

use kiri_core::launch::console::ConsoleSocket;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::unix::{OwnedReadHalf, OwnedWriteHalf},
    sync::{
        mpsc::{UnboundedReceiver, unbounded_channel},
        oneshot,
    },
};

/// Uses a thread of its own because reading from a terminal cannot be cancelled: it must not keep kiri from exiting.
pub fn read_lines(mut input: impl BufRead + Send + 'static) -> UnboundedReceiver<Vec<u8>> {
    let (sender, lines) = unbounded_channel();
    thread::spawn(move || {
        loop {
            let mut line = Vec::new();
            match input.read_until(b'\n', &mut line) {
                Ok(1..) if sender.send(line).is_ok() => {}
                _ => return,
            }
        }
    });
    lines
}

/// Ends when the game closes the connection, or when `game_ended` resolves before the game has connected.
pub async fn connect(
    socket: ConsoleSocket,
    commands: UnboundedReceiver<Vec<u8>>,
    answers: impl Write,
    game_ended: oneshot::Receiver<()>,
) -> io::Result<()> {
    let stream = tokio::select! {
        biased;
        connected = socket.accept() => connected?,
        _ = game_ended => return Ok(()),
    };
    let (from_game, to_game) = stream.into_split();
    let sending = async {
        let _ = send(commands, to_game).await;
        future::pending().await
    };
    tokio::select! {
        received = receive(from_game, answers) => received,
        never = sending => never,
    }
}

async fn send(
    mut commands: UnboundedReceiver<Vec<u8>>,
    mut to_game: OwnedWriteHalf,
) -> io::Result<()> {
    while let Some(mut line) = commands.recv().await {
        if !line.ends_with(b"\n") {
            line.push(b'\n');
        }

        to_game.write_all(&line).await?;
    }

    Ok(())
}

async fn receive(from_game: OwnedReadHalf, mut answers: impl Write) -> io::Result<()> {
    let mut reader = BufReader::new(from_game);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).await? > 0 {
        answers.write_all(&line)?;
        answers.flush()?;
        line.clear();
    }

    Ok(())
}
