// The program the harness runs (node /bot/main.ts): every case of /input/cases.json answered with makefun-diff
// 1.0.0's patch by solve.js, written to /output/answers.json. MAKEFUN_INPUT_DIR and MAKEFUN_OUTPUT_DIR stand in for
// /input and /output outside a container.
import { setFlagsFromString } from 'node:v8';

setFlagsFromString('--no-incremental-marking');
const { answerFile } = await import('./solve.js');
answerFile(`${process.env.MAKEFUN_INPUT_DIR ?? '/input'}/cases.json`, `${process.env.MAKEFUN_OUTPUT_DIR ?? '/output'}/answers.json`);
