package kiri.headless;

import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeModel;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.FieldModel;
import java.lang.classfile.MethodModel;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.reflect.AccessFlag;
import java.lang.reflect.Method;
import java.util.NoSuchElementException;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import java.util.function.Predicate;

final class Edits {
    private Edits() {}

    static MethodModel method(ClassModel model, String name) {
        return model.methods().stream()
                .filter(method -> method.methodName().equalsString(name) && !method.flags().has(AccessFlag.BRIDGE))
                .findFirst()
                .orElseThrow(() -> missing(model, name));
    }

    static FieldModel field(ClassModel model, String name) {
        return model.fields().stream()
                .filter(field -> field.fieldName().equalsString(name))
                .findFirst()
                .orElseThrow(() -> missing(model, name));
    }

    static void getField(CodeBuilder code, ClassModel owner, FieldModel field) {
        code.aload(0).getfield(owner.thisClass().asSymbol(), field.fieldName().stringValue(), field.fieldTypeSymbol());
    }

    static void call(CodeBuilder code, ClassModel owner, String name) {
        code.invokevirtual(owner.thisClass().asSymbol(), name, method(owner, name).methodTypeSymbol());
    }

    static CodeBuilder callAgent(
            CodeBuilder code, Class<?> owner, String name, Class<?> parameter, Consumer<CodeBuilder> argument) {
        ClassDesc classLoader = ClassLoader.class.describeConstable().orElseThrow();
        ClassDesc method = Method.class.describeConstable().orElseThrow();
        code.invokestatic(classLoader, "getSystemClassLoader", MethodTypeDesc.of(classLoader))
                .ldc(owner.getName())
                .invokevirtual(classLoader, "loadClass",
                        MethodTypeDesc.of(ConstantDescs.CD_Class, ConstantDescs.CD_String))
                .ldc(name)
                .iconst_1().anewarray(ConstantDescs.CD_Class)
                .dup().iconst_0().ldc(parameter.describeConstable().orElseThrow()).aastore()
                .invokevirtual(ConstantDescs.CD_Class, "getMethod",
                        MethodTypeDesc.of(method, ConstantDescs.CD_String, ConstantDescs.CD_Class.arrayType()))
                .aconst_null()
                .iconst_1().anewarray(ConstantDescs.CD_Object)
                .dup().iconst_0();
        argument.accept(code);
        return code.aastore()
                .invokevirtual(method, "invoke",
                        MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_Object,
                                ConstantDescs.CD_Object.arrayType()));
    }

    static ClassTransform replaceBody(ClassModel model, String name, Consumer<CodeBuilder> body) {
        MethodModel replaced = method(model, name);
        return (builder, element) -> {
            if (element == replaced) {
                builder.withMethodBody(
                        replaced.methodName(), replaced.methodType(), replaced.flags().flagsMask(), body);
            } else {
                builder.with(element);
            }
        };
    }

    static ClassTransform doNothing(ClassModel model, String name) {
        return replaceBody(model, name, CodeBuilder::return_);
    }

    static ClassTransform prepend(ClassModel model, String name, Consumer<CodeBuilder> start) {
        MethodModel extended = method(model, name);
        return ClassTransform.transformingMethodBodies(method -> method == extended, new CodeTransform() {
            @Override
            public void atStart(CodeBuilder code) {
                start.accept(code);
            }

            @Override
            public void accept(CodeBuilder code, CodeElement element) {
                code.with(element);
            }
        });
    }

    static ClassTransform replaceEach(
            ClassModel model, Predicate<CodeElement> isReplaced, BiConsumer<CodeBuilder, CodeElement> replacement) {
        boolean found = model.methods().stream()
                .flatMap(method -> method.code().stream())
                .flatMap(CodeModel::elementStream)
                .anyMatch(isReplaced);
        if (!found) {
            throw missing(model, "instruction to replace");
        }

        return ClassTransform.transformingMethodBodies((code, element) -> {
            if (isReplaced.test(element)) {
                replacement.accept(code, element);
            } else {
                code.with(element);
            }
        });
    }

    static boolean isCall(CodeElement element, String name) {
        return element instanceof InvokeInstruction call && call.name().equalsString(name);
    }

    private static NoSuchElementException missing(ClassModel model, String name) {
        return new NoSuchElementException(model.thisClass().asInternalName() + " has no " + name);
    }
}
