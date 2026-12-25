package kiri.headless;

import java.io.IOException;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.constant.ClassDesc;

record GameClasses(ClassFile classFile, ClassLoader loader) {
    ClassModel read(ClassDesc type) throws IOException {
        String descriptor = type.descriptorString();
        String resource = descriptor.substring(1, descriptor.length() - 1) + ".class";
        try (InputStream stream = loader.getResourceAsStream(resource)) {
            if (stream == null) {
                throw new IOException("missing " + resource);
            }

            return classFile.parse(stream.readAllBytes());
        }
    }
}
