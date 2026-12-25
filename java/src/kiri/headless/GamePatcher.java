package kiri.headless;

import java.io.IOException;
import java.io.InputStream;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.FieldModel;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.Opcode;
import java.lang.classfile.TypeKind;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.reflect.Method;
import java.security.ProtectionDomain;
import java.util.List;
import java.util.NoSuchElementException;
import java.util.Set;
import java.util.function.BiConsumer;
import java.util.function.Predicate;

final class GamePatcher implements ClassFileTransformer {
    private static final String FORGE_LOADING_WINDOW = "net/minecraftforge/fml/loading/ImmediateWindowHandler";
    private static final String NEOFORGE_LOADING_WINDOW = "net/neoforged/fml/loading/ImmediateWindowHandler";
    private static final String GUI = "net/minecraft/client/gui/Gui";
    private static final String LOADING_WINDOW_CHECK = "getBoolConfigValue";
    private static final ClassDesc OPTIONS = ClassDesc.of("net.minecraft.client.Options");
    private static final String FIRST_START_OPTION = "onboardAccessibility";
    private static final String NATIVE_LIBRARIES = "com/mojang/blaze3d/platform/NativeLibrariesBootstrap";
    private static final String OPENGL_METHOD = "loadOpenGL";
    private static final String GRAPHICS_API = "net/minecraft/client/PreferredGraphicsApi";
    private static final String BACKENDS_METHOD = "getBackendsToTry";
    private static final String MINECRAFT = "net/minecraft/client/Minecraft";
    private static final String FRAME_METHOD = "renderFrame";
    private static final ClassDesc GAME_RENDERER = ClassDesc.of("net.minecraft.client.renderer.GameRenderer");
    private static final Set<String> DRAWING_METHODS = Set.of("extract", "render");
    private static final List<String> SCREEN_GETTERS = List.of("screen", "overlay");

    private final boolean renders;

    GamePatcher(boolean renders) {
        this.renders = renders;
    }

    @Override
    public byte[] transform(
            ClassLoader loader, String name, Class<?> redefined, ProtectionDomain domain, byte[] contents) {
        return switch (name) {
            case FORGE_LOADING_WINDOW, NEOFORGE_LOADING_WINDOW -> skipLoadingWindow(loader, contents);
            case GUI -> skipFirstStartScreen(loader, contents);
            case NATIVE_LIBRARIES -> renders ? null : skipOpenGl(loader, contents);
            case GRAPHICS_API -> renders ? null : replaceBackends(loader, contents);
            case MINECRAFT -> renders ? null : skipHiddenFrames(loader, contents);
            case null, default -> null;
        };
    }

    private static byte[] skipLoadingWindow(ClassLoader loader, byte[] contents) {
        try {
            return answerNo(loader, contents, GamePatcher::isLoadingWindowCheck,
                    (code, check) -> code.with(check).pop());
        } catch (RuntimeException exception) {
            Agent.warn("the mod loader may still open its loading window: " + exception);
            return null;
        }
    }

    private static byte[] skipFirstStartScreen(ClassLoader loader, byte[] contents) {
        try {
            return answerNo(loader, contents, GamePatcher::isFirstStartCheck, (code, check) -> code.pop());
        } catch (RuntimeException exception) {
            Agent.warn("the first start screen may wait for a click: " + exception);
            return null;
        }
    }

    private static byte[] answerNo(
            ClassLoader loader, byte[] contents, Predicate<CodeElement> isCheck,
            BiConsumer<CodeBuilder, CodeElement> removeCheck) {
        ClassFile classFile = classFile(loader);
        return classFile.transformClass(classFile.parse(contents), ClassTransform.transformingMethodBodies(
                (code, element) -> {
                    if (isCheck.test(element)) {
                        removeCheck.accept(code, element);
                        code.iconst_0();
                    } else {
                        code.with(element);
                    }
                }));
    }

    private static boolean isLoadingWindowCheck(CodeElement element) {
        return element instanceof InvokeInstruction call && call.name().equalsString(LOADING_WINDOW_CHECK);
    }

    private static boolean isFirstStartCheck(CodeElement element) {
        return element instanceof FieldInstruction access
                && access.opcode() == Opcode.GETFIELD
                && access.owner().asSymbol().equals(OPTIONS)
                && access.name().equalsString(FIRST_START_OPTION);
    }

    private static byte[] skipOpenGl(ClassLoader loader, byte[] contents) {
        try {
            return replaceMethod(loader, contents, OPENGL_METHOD, (code, descriptor) -> code.return_());
        } catch (RuntimeException exception) {
            Agent.warn("the game may still need OpenGL to be installed: " + exception);
            return null;
        }
    }

    private static byte[] replaceBackends(ClassLoader loader, byte[] contents) {
        try {
            return replaceMethod(loader, contents, BACKENDS_METHOD,
                    (code, descriptor) -> returnEmptyBackends(code, descriptor.returnType()));
        } catch (RuntimeException exception) {
            Agent.stopUnsupported(exception);
            return null;
        }
    }

    private static byte[] replaceMethod(
            ClassLoader loader, byte[] contents, String name, BiConsumer<CodeBuilder, MethodTypeDesc> body) {
        ClassFile classFile = classFile(loader);
        ClassModel model = classFile.parse(contents);
        MethodModel replaced = method(model, name);
        MethodTypeDesc descriptor = replaced.methodTypeSymbol();
        return classFile.transformClass(model, (builder, element) -> {
            if (element == replaced) {
                builder.withMethodBody(
                        name, descriptor, replaced.flags().flagsMask(), code -> body.accept(code, descriptor));
            } else {
                builder.with(element);
            }
        });
    }

    private static void returnEmptyBackends(CodeBuilder code, ClassDesc backends) {
        ClassDesc classLoader = ClassLoader.class.describeConstable().orElseThrow();
        ClassDesc method = Method.class.describeConstable().orElseThrow();
        code.invokestatic(classLoader, "getSystemClassLoader", MethodTypeDesc.of(classLoader))
                .ldc(EmptyBackend.class.getName())
                .invokevirtual(classLoader, "loadClass",
                        MethodTypeDesc.of(ConstantDescs.CD_Class, ConstantDescs.CD_String))
                .ldc("all")
                .iconst_1().anewarray(ConstantDescs.CD_Class)
                .dup().iconst_0().ldc(ConstantDescs.CD_Class).aastore()
                .invokevirtual(ConstantDescs.CD_Class, "getMethod",
                        MethodTypeDesc.of(method, ConstantDescs.CD_String, ConstantDescs.CD_Class.arrayType()))
                .aconst_null()
                .iconst_1().anewarray(ConstantDescs.CD_Object)
                .dup().iconst_0().ldc(backends.componentType()).aastore()
                .invokevirtual(method, "invoke",
                        MethodTypeDesc.of(ConstantDescs.CD_Object, ConstantDescs.CD_Object,
                                ConstantDescs.CD_Object.arrayType()))
                .checkcast(backends)
                .areturn();
    }

    private static byte[] skipHiddenFrames(ClassLoader loader, byte[] contents) {
        try {
            ClassFile classFile = classFile(loader);
            ClassModel model = classFile.parse(contents);
            FieldModel gui = model.fields().stream()
                    .filter(field -> field.fieldName().equalsString("gui"))
                    .findFirst()
                    .orElseThrow();
            ClassModel guiModel = classFile.parse(read(loader, gui.fieldTypeSymbol()));
            List<MethodModel> getters = SCREEN_GETTERS.stream().map(name -> method(guiModel, name)).toList();
            FrameSkipper skipper = new FrameSkipper(model.thisClass().asSymbol(), gui, getters);
            return classFile.transformClass(model, ClassTransform.transformingMethodBodies(
                    method -> method.methodName().equalsString(FRAME_METHOD), CodeTransform.ofStateful(() -> skipper)));
        } catch (RuntimeException | IOException exception) {
            Agent.warn("cannot skip frames, the game will need more CPU time: " + exception);
            return null;
        }
    }

    private static ClassFile classFile(ClassLoader loader) {
        ClassHierarchyResolver resolver = ClassHierarchyResolver.ofResourceParsing(loader)
                .orElse(ClassHierarchyResolver.defaultResolver());
        return ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(resolver));
    }

    private static MethodModel method(ClassModel model, String name) {
        return model.methods().stream()
                .filter(method -> method.methodName().equalsString(name))
                .findFirst()
                .orElseThrow(() -> new NoSuchElementException(model.thisClass().asInternalName() + "." + name));
    }

    private static byte[] read(ClassLoader loader, ClassDesc type) throws IOException {
        String descriptor = type.descriptorString();
        String resource = descriptor.substring(1, descriptor.length() - 1) + ".class";
        try (InputStream stream = loader.getResourceAsStream(resource)) {
            if (stream == null) {
                throw new IOException("missing " + resource);
            }

            return stream.readAllBytes();
        }
    }

    private static final class FrameSkipper implements CodeTransform {
        private final ClassDesc minecraft;
        private final FieldModel gui;
        private final List<MethodModel> screenGetters;
        private int visible;

        private FrameSkipper(ClassDesc minecraft, FieldModel gui, List<MethodModel> screenGetters) {
            this.minecraft = minecraft;
            this.gui = gui;
            this.screenGetters = screenGetters;
        }

        @Override
        public void atStart(CodeBuilder code) {
            visible = code.allocateLocal(TypeKind.INT);
            Label shown = code.newLabel();
            Label decided = code.newLabel();
            for (MethodModel getter : screenGetters) {
                code.aload(0)
                        .getfield(minecraft, gui.fieldName().stringValue(), gui.fieldTypeSymbol())
                        .invokevirtual(gui.fieldTypeSymbol(), getter.methodName().stringValue(),
                                getter.methodTypeSymbol())
                        .ifnonnull(shown);
            }

            code.iconst_0().istore(visible).goto_(decided)
                    .labelBinding(shown).iconst_1().istore(visible)
                    .labelBinding(decided);
        }

        @Override
        public void accept(CodeBuilder code, CodeElement element) {
            if (element instanceof InvokeInstruction call
                    && call.owner().asSymbol().equals(GAME_RENDERER)
                    && DRAWING_METHODS.contains(call.name().stringValue())
                    && call.typeSymbol().returnType().equals(ConstantDescs.CD_void)) {
                Label skipped = code.newLabel();
                Label done = code.newLabel();
                code.iload(visible).ifeq(skipped).with(call).goto_(done).labelBinding(skipped);
                popArguments(code, call.typeSymbol());
                code.pop().labelBinding(done);
            } else {
                code.with(element);
            }
        }

        private static void popArguments(CodeBuilder code, MethodTypeDesc descriptor) {
            for (ClassDesc parameter : descriptor.parameterList().reversed()) {
                if (TypeKind.from(parameter).slotSize() == 2) {
                    code.pop2();
                } else {
                    code.pop();
                }
            }
        }
    }
}
