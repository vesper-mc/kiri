package kiri.headless;

import java.io.IOException;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.util.function.Consumer;

record GamePatch(Edit edit, Consumer<Exception> failure) {
    @FunctionalInterface
    interface Edit {
        ClassTransform of(GameClasses classes, ClassModel model) throws IOException;
    }

    static GamePatch required(String consequence, Edit edit) {
        return new GamePatch(edit, exception -> Agent.stop(consequence, exception));
    }

    static GamePatch optional(String consequence, Edit edit) {
        return new GamePatch(edit, exception -> Agent.warn(consequence + ": " + exception));
    }

    void reportFailure(Exception exception) {
        failure.accept(exception);
    }
}
