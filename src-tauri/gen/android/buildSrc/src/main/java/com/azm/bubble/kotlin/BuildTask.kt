import java.io.File
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.logging.LogLevel
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction
import javax.inject.Inject
import org.gradle.process.ExecOperations

abstract class BuildTask : DefaultTask() {
    @get:Inject
    abstract val execOperations: ExecOperations

    @Input
    var rootDirRel: String? = null
    @Input
    var projectDir: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null

    @TaskAction
    fun assemble() {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val projectDir = projectDir ?: throw GradleException("projectDir cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")

        val workDir = File(projectDir, rootDirRel)
        val script = cliScript(workDir)
        val runs = if (script == null) {
            listOf("tauri" to listOf("android", "android-studio-script"))
        } else {
            val cli = listOf(script.absolutePath, "android", "android-studio-script")
            listOf(
                "node" to cli,
                """C:\Program Files\nodejs\node.exe""" to cli,
            )
        }

        var last: Exception? = null
        for ((executable, invocation) in runs) {
            try {
                runTauriCli(workDir, executable, invocation, release, target)
                return
            } catch (e: java.io.IOException) {
                last = e
            }
        }
        throw last ?: GradleException("no Tauri CLI available to build the $target library")
    }

    fun runTauriCli(
        workDir: File,
        executable: String,
        invocation: List<String>,
        release: Boolean,
        target: String,
    ) {
        execOperations.exec {
            workingDir(workDir)
            this.executable(executable)
            val args = invocation.toMutableList()
            if (logger.isEnabled(LogLevel.DEBUG)) {
                args.add("-vv")
            } else if (logger.isEnabled(LogLevel.INFO)) {
                args.add("-v")
            }
            if (release) {
                args.add("--release")
            }
            args.add("--target")
            args.add(target)
            args(args)
        }.assertNormalExitValue()
    }

    // This task re-enters the Tauri CLI, so the command is resolved from the repo
    // instead of being frozen to whatever launcher first ran `tauri android init`.
    fun cliScript(workDir: File): File? =
        generateSequence(workDir) { it.parentFile }
            .map { File(it, "node_modules/@tauri-apps/cli/tauri.js") }
            .firstOrNull { it.isFile }
}
