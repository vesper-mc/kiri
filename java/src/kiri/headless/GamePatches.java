package kiri.headless;

import static java.util.Map.entry;

import java.io.IOException;
import java.lang.classfile.ClassModel;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.FieldModel;
import java.lang.classfile.Label;
import java.lang.classfile.MethodModel;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.FieldInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.locks.LockSupport;

final class GamePatches {
    private static final ClassDesc OPTIONS = ClassDesc.of("net.minecraft.client.Options");
    private static final ClassDesc GAME_RENDERER = ClassDesc.of("net.minecraft.client.renderer.GameRenderer");
    private static final ClassDesc BLOCK_POSITION = ClassDesc.of("net.minecraft.core.BlockPos");
    private static final ClassDesc UTIL = ClassDesc.of("net.minecraft.util.Util");
    private static final ClassDesc FLOAT_OPERATOR = ClassDesc.of("it.unimi.dsi.fastutil.floats.FloatUnaryOperator");
    private static final int BLOCKS_PER_CHUNK = 16;
    private static final long NANOSECONDS_PER_MILLISECOND = 1_000_000;

    private static final String FRAME_TIMER = "net/minecraft/client/DeltaTracker$Timer";

    private static final Map<String, GamePatch> WITHOUT_WINDOW = Map.of(
            "net/minecraftforge/fml/loading/ImmediateWindowHandler", loadingWindow(),
            "net/neoforged/fml/loading/ImmediateWindowHandler", loadingWindow(),
            "net/minecraft/client/gui/Gui",
            GamePatch.optional("the first start screen may wait for a click", GamePatches::skipFirstStartScreen),
            "com/mojang/blaze3d/platform/InputConstants",
            GamePatch.optional("closing a screen may turn the view", GamePatches::leaveCursorAlone));

    private static final Map<String, GamePatch> WITHOUT_RENDERING = Map.ofEntries(
            entry("net/minecraft/client/PreferredGraphicsApi",
                    GamePatch.required(EmptyBackend.UNSUPPORTED, GamePatches::useEmptyBackend)),
            entry("com/mojang/blaze3d/platform/NativeLibrariesBootstrap",
                    GamePatch.optional("the game may still need OpenGL to be installed", skip("loadOpenGL"))),
            entry("net/minecraft/client/Minecraft",
                    GamePatch.optional("frames are still drawn", GamePatches::skipDrawing)),
            entry("net/minecraft/client/multiplayer/LevelLoadTracker$WaitingForPlayerChunk",
                    GamePatch.optional("joining a world may take 30 seconds", GamePatches::waitForChunksOnly)),
            entry("net/minecraft/client/multiplayer/ClientLevel",
                    GamePatch.optional("memory use may grow while exploring", GamePatches::forgetChunkUpdates)),
            entry("net/minecraft/client/renderer/extract/LevelExtractor",
                    GamePatch.optional("memory use may grow over time", skip("queueTransientBlock"))),
            entry(FRAME_TIMER,
                    GamePatch.optional("frames are not aligned to ticks", GamePatches::waitForNextTick)),
            entry("net/minecraft/client/particle/ParticleEngine",
                    GamePatch.optional("particles are still simulated", skip("add"))),
            entry("net/minecraft/client/resources/model/sprite/AtlasManager",
                    GamePatch.optional("textures are still scaled down", GamePatches::skipMipLevels)),
            entry("net/minecraft/client/renderer/texture/TextureAtlas",
                    GamePatch.optional("textures are still animated", skip("cycleAnimationFrames"))),
            entry("net/minecraft/client/sounds/SoundEngine",
                    GamePatch.optional("sounds are still decoded", skip("loadLibrary"))));

    private GamePatches() {}

    static Map<String, GamePatch> withoutWindow() {
        return WITHOUT_WINDOW;
    }

    static Map<String, GamePatch> withoutRendering() {
        Map<String, GamePatch> patches = new HashMap<>(WITHOUT_WINDOW);
        patches.putAll(WITHOUT_RENDERING);
        return patches;
    }

    static Map<String, GamePatch> withoutRenderingAtFullRate() {
        Map<String, GamePatch> patches = withoutRendering();
        patches.remove(FRAME_TIMER);
        return patches;
    }

    private static GamePatch.Edit skip(String method) {
        return (classes, model) -> Edits.doNothing(model, method);
    }

    private static ClassTransform leaveCursorAlone(GameClasses classes, ClassModel model) {
        return Edits.doNothing(model, "grabMouse").andThen(Edits.doNothing(model, "releaseMouse"));
    }

    private static GamePatch loadingWindow() {
        return GamePatch.optional("the mod loader may still open its loading window", (classes, model) ->
                Edits.replaceEach(model, element -> Edits.isCall(element, "getBoolConfigValue"),
                        (code, check) -> code.with(check).pop().iconst_0()));
    }

    private static ClassTransform skipFirstStartScreen(GameClasses classes, ClassModel model) {
        return Edits.replaceEach(model, GamePatches::isFirstStartOption, (code, option) -> code.pop().iconst_0());
    }

    private static boolean isFirstStartOption(CodeElement element) {
        return element instanceof FieldInstruction access
                && access.opcode() == Opcode.GETFIELD
                && access.owner().asSymbol().equals(OPTIONS)
                && access.name().equalsString("onboardAccessibility");
    }

    private static ClassTransform useEmptyBackend(GameClasses classes, ClassModel model) {
        String name = "getBackendsToTry";
        ClassDesc backends = Edits.method(model, name).methodTypeSymbol().returnType();
        return Edits.replaceBody(model, name, code -> returnEmptyBackends(code, backends));
    }

    private static void returnEmptyBackends(CodeBuilder code, ClassDesc backends) {
        Edits.callAgent(code, EmptyBackend.class, "all", Class.class, value -> value.ldc(backends.componentType()))
                .checkcast(backends)
                .areturn();
    }

    private static ClassTransform skipDrawing(GameClasses classes, ClassModel model) throws IOException {
        FieldModel gui = Edits.field(model, "gui");
        ClassModel guiModel = classes.read(gui.fieldTypeSymbol());
        List<MethodModel> screenGetters = List.of(Edits.method(guiModel, "screen"), Edits.method(guiModel, "overlay"));
        return Edits.replaceEach(model, GamePatches::isDrawing, (code, element) -> {
            InvokeInstruction call = (InvokeInstruction) element;
            if (call.typeSymbol().parameterCount() == 0) {
                code.pop();
                return;
            }

            Label shown = code.newLabel();
            Label done = code.newLabel();
            code.pop();
            for (MethodModel getter : screenGetters) {
                Edits.getField(code, model, gui);
                Edits.call(code, guiModel, getter.methodName().stringValue());
                code.ifnonnull(shown);
            }

            code.pop2().goto_(done).labelBinding(shown).iconst_0().with(call).labelBinding(done);
        });
    }

    private static boolean isDrawing(CodeElement element) {
        return element instanceof InvokeInstruction call
                && call.owner().asSymbol().equals(GAME_RENDERER)
                && (isDrawing(call, "extract", "(Lnet/minecraft/client/DeltaTracker;Z)V")
                        || isDrawing(call, "render", "()V"));
    }

    private static boolean isDrawing(InvokeInstruction call, String name, String descriptor) {
        return call.name().equalsString(name) && call.type().equalsString(descriptor);
    }

    private static ClassTransform waitForChunksOnly(GameClasses classes, ClassModel model) {
        FieldModel level = Edits.field(model, "level");
        FieldModel player = Edits.field(model, "player");
        ClassTransform usePlayerHeight = Edits.replaceEach(
                model, element -> Edits.isCall(element, "blockPosition"), (code, cameraPosition) -> {
                    code.pop();
                    getBlockPosition(code, model, player);
                });
        ClassTransform useLoadedChunks = Edits.replaceEach(
                model, element -> Edits.isCall(element, "get"), (code, sectionReady) -> {
                    code.pop().iconst_1();
                    for (int x = -BLOCKS_PER_CHUNK; x <= BLOCKS_PER_CHUNK; x += BLOCKS_PER_CHUNK) {
                        for (int z = -BLOCKS_PER_CHUNK; z <= BLOCKS_PER_CHUNK; z += BLOCKS_PER_CHUNK) {
                            Edits.getField(code, model, level);
                            getBlockPosition(code, model, player);
                            code.loadConstant(x).iconst_0().loadConstant(z)
                                    .invokevirtual(BLOCK_POSITION, "offset",
                                            MethodTypeDesc.of(BLOCK_POSITION, ConstantDescs.CD_int, ConstantDescs.CD_int,
                                                    ConstantDescs.CD_int))
                                    .invokevirtual(level.fieldTypeSymbol(), "isLoaded",
                                            MethodTypeDesc.of(ConstantDescs.CD_boolean, BLOCK_POSITION))
                                    .iand();
                        }
                    }
                });
        return usePlayerHeight.andThen(useLoadedChunks);
    }

    private static void getBlockPosition(CodeBuilder code, ClassModel owner, FieldModel entity) {
        Edits.getField(code, owner, entity);
        code.invokevirtual(entity.fieldTypeSymbol(), "blockPosition", MethodTypeDesc.of(BLOCK_POSITION));
    }

    private static ClassTransform forgetChunkUpdates(GameClasses classes, ClassModel model) throws IOException {
        FieldModel chunks = Edits.field(model, "chunkSource");
        ClassModel chunksModel = classes.read(chunks.fieldTypeSymbol());
        Edits.method(chunksModel, "flipUpdateTrackingSets");
        return Edits.doNothing(model, "animateTick").andThen(Edits.prepend(model, "update", code -> {
            Edits.getField(code, model, chunks);
            Edits.call(code, chunksModel, "flipUpdateTrackingSets");
        }));
    }

    private static ClassTransform waitForNextTick(GameClasses classes, ClassModel model) {
        FieldModel lastTime = Edits.field(model, "lastMs");
        FieldModel partOfTick = Edits.field(model, "deltaTickResidual");
        FieldModel tickLength = Edits.field(model, "msPerTick");
        FieldModel currentTickLength = Edits.field(model, "targetMsptProvider");
        int now = 1;
        return Edits.prepend(model, "advanceGameTime", code -> {
            code.fconst_1();
            Edits.getField(code, model, partOfTick);
            code.fsub();
            Edits.getField(code, model, currentTickLength);
            Edits.getField(code, model, tickLength);
            code.invokeinterface(FLOAT_OPERATOR, "apply",
                            MethodTypeDesc.of(ConstantDescs.CD_float, ConstantDescs.CD_float))
                    .fmul().f2d()
                    .invokestatic(Math.class.describeConstable().orElseThrow(), "ceil",
                            MethodTypeDesc.of(ConstantDescs.CD_double, ConstantDescs.CD_double))
                    .d2l();
            Edits.getField(code, model, lastTime);
            code.ladd().lload(now).lsub()
                    .ldc(NANOSECONDS_PER_MILLISECOND).lmul()
                    .invokestatic(LockSupport.class.describeConstable().orElseThrow(), "parkNanos",
                            MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_long))
                    .invokestatic(UTIL, "getMillis", MethodTypeDesc.of(ConstantDescs.CD_long))
                    .lstore(now);
        });
    }

    private static ClassTransform skipMipLevels(GameClasses classes, ClassModel model) {
        return Edits.replaceEach(model, GamePatches::isMipLevelAssignment,
                (code, assignment) -> code.pop().iconst_0().with(assignment));
    }

    private static boolean isMipLevelAssignment(CodeElement element) {
        return element instanceof FieldInstruction access
                && access.opcode() == Opcode.PUTFIELD
                && access.name().equalsString("maxMipmapLevels");
    }
}
