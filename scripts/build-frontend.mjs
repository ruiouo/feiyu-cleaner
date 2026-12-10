/**
 * 前端构建入口：把临时目录钉在项目内，再跑 tsc + vite build。
 *
 * 【为什么不直接写 "tsc && vite build"】
 * 项目所在盘带「低完整性标签」。esbuild 在转译阶段会往系统 Temp 里写中间文件，
 * 之后清理时被拒绝（remove ... Access is denied），构建直接失败 —— 看起来像
 * esbuild 坏了，其实是完整性标签不匹配：低完整性进程删不掉中完整性目录里的文件。
 *
 * 把 TMP/TEMP 指到项目内的 .tmp-build，两者完整性一致，清理就能成功。
 * 打包时 tauri 的 beforeBuildCommand 也走这个脚本，所以只需改这一处。
 */
import { spawnSync } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// 这个脚本在 scripts/ 下，项目根是它的上一级。
const projectRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const tmpDir = path.join(projectRoot, '.tmp-build');

mkdirSync(tmpDir, { recursive: true });

const env = {
    ...process.env,
    TMP: tmpDir,
    TEMP: tmpDir,
};

// 先做类型检查（tsc 不产出文件，纯校验），再交给 vite 打包。
// 两步分开是为了让失败原因一眼可辨：类型错和打包错不是同一回事。
for (const [command, args] of [
    ['npx', ['tsc']],
    ['npx', ['vite', 'build']],
]) {
    const result = spawnSync(command, args, {
        cwd: projectRoot,
        env,
        stdio: 'inherit',
        shell: true,
    });
    if (result.status !== 0) {
        process.exit(result.status ?? 1);
    }
}
