#!/usr/bin/env bun
/**
 * Verificación automatizada de presupuestos OPT-001..004 para el binario Brisa.
 * Soporta Linux y Windows Tier 1 nativos (DP-001).
 */

import { readFileSync, statSync } from "node:fs";

const MAX_BINARY_BYTES = 5 * 1024 * 1024; // OPT-001: < 5 MiB
const MAX_RSS_BYTES = 20 * 1024 * 1024; // OPT-003: < 20 MiB

interface CliArgs {
  binary: string;
  maxColdStartMs: number;
}

interface ProcSample {
  rssBytes: number;
  cpuTicks: bigint;
}

function printUsage(): void {
  console.log(
    [
      "Uso: bun run scripts/check-budgets.ts <binary> [--max-cold-start-ms <ms>]",
      "",
      "Verifica presupuestos OPT-001..004 sobre el binario release de Brisa.",
      "",
      "Opciones:",
      "  --max-cold-start-ms <ms>  Umbral máximo de mediana de arranque en frío (default: 10.0)",
      "  -h, --help                Muestra esta ayuda",
    ].join("\n"),
  );
}

function parsePositiveFloat(raw: string, flagName: string): number {
  const value = Number.parseFloat(raw);
  if (!Number.isFinite(value) || value <= 0) {
    throw new Error(`Valor inválido para ${flagName}: ${raw}`);
  }
  return value;
}

function parseArgs(argv: string[]): CliArgs | null {
  let binary: string | null = null;
  let maxColdStartMs = 10.0;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "-h" || arg === "--help") {
      printUsage();
      return null;
    }
    if (arg === "--max-cold-start-ms") {
      const next = argv[i + 1];
      if (!next) {
        throw new Error("Falta el valor numérico después de --max-cold-start-ms");
      }
      maxColdStartMs = parsePositiveFloat(next, "--max-cold-start-ms");
      i += 1;
      continue;
    }
    if (arg.startsWith("--max-cold-start-ms=")) {
      maxColdStartMs = parsePositiveFloat(
        arg.slice("--max-cold-start-ms=".length),
        "--max-cold-start-ms",
      );
      continue;
    }
    if (arg.startsWith("-")) {
      throw new Error(`Opción desconocida: ${arg}`);
    }
    if (binary !== null) {
      throw new Error(`Argumento posicional inesperado: ${arg}`);
    }
    binary = arg;
  }

  if (!binary) {
    throw new Error("Debe indicar la ruta al binario release de brisa");
  }

  return { binary, maxColdStartMs };
}

function measureColdStartMs(binPath: string, runs = 20): { medianMs: number; p95Ms: number } {
  const times: number[] = [];
  for (let i = 0; i < runs; i += 1) {
    const t0 = Bun.nanoseconds();
    const res = Bun.spawnSync([binPath, "--version"], {
      stdout: "ignore",
      stderr: "ignore",
    });
    if (res.exitCode !== 0) {
      throw new Error(`El binario falló al ejecutar --version (exitCode=${res.exitCode})`);
    }
    times.push((Bun.nanoseconds() - t0) / 1_000_000);
  }

  times.sort((a, b) => a - b);
  const mid = Math.floor(times.length / 2);
  const medianMs =
    times.length % 2 === 0 ? (times[mid - 1] + times[mid]) / 2 : times[mid];
  const p95Idx = Math.max(0, Math.min(times.length - 1, Math.floor(times.length * 0.95) - 1));
  return { medianMs, p95Ms: times[p95Idx] };
}

function readLinuxProc(pid: number): ProcSample {
  const statusTxt = readFileSync(`/proc/${pid}/status`, "utf8");
  let rssKiB = 0;
  for (const line of statusTxt.split("\n")) {
    if (line.startsWith("VmRSS:")) {
      const parts = line.trim().split(/\s+/);
      rssKiB = Number.parseInt(parts[1] ?? "0", 10);
      break;
    }
  }

  const statTxt = readFileSync(`/proc/${pid}/stat`, "utf8");
  const commEnd = statTxt.lastIndexOf(")");
  if (commEnd === -1) {
    throw new Error(`Formato inesperado en /proc/${pid}/stat`);
  }
  // Tras ") ", el campo index 0 corresponde al campo 3 (state); utime=14 (idx 11), stime=15 (idx 12).
  const fields = statTxt.slice(commEnd + 2).trim().split(/\s+/);
  const utime = BigInt(fields[11] ?? "0");
  const stime = BigInt(fields[12] ?? "0");

  return {
    rssBytes: rssKiB * 1024,
    cpuTicks: utime + stime,
  };
}

async function readWindowsProc(pid: number): Promise<ProcSample> {
  if (process.arch !== "x64" && process.arch !== "arm64") {
    throw new Error(`Arquitectura Windows no soportada para FFI: ${process.arch}`);
  }

  const { dlopen, FFIType, ptr } = await import("bun:ffi");

  const kernel32 = dlopen("kernel32.dll", {
    OpenProcess: {
      args: [FFIType.u32, FFIType.u32, FFIType.u32],
      returns: FFIType.ptr,
    },
    GetProcessTimes: {
      args: [FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.ptr, FFIType.ptr],
      returns: FFIType.u32,
    },
    CloseHandle: {
      args: [FFIType.ptr],
      returns: FFIType.u32,
    },
  });

  const psapi = dlopen("psapi.dll", {
    GetProcessMemoryInfo: {
      args: [FFIType.ptr, FFIType.ptr, FFIType.u32],
      returns: FFIType.u32,
    },
  });

  const PROCESS_QUERY_INFORMATION = 0x0400;
  const PROCESS_VM_READ = 0x0010;
  const handle = kernel32.symbols.OpenProcess(
    PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
    0,
    pid,
  );
  if (!handle) {
    kernel32.close();
    psapi.close();
    throw new Error(`OpenProcess falló para pid ${pid}`);
  }

  try {
    // PROCESS_MEMORY_COUNTERS en Windows 64-bit: 72 bytes; cb=0..4, WorkingSetSize=16..24.
    const pmcBuf = new Uint8Array(72);
    const pmcView = new DataView(pmcBuf.buffer);
    pmcView.setUint32(0, pmcBuf.byteLength, true);
    if (psapi.symbols.GetProcessMemoryInfo(handle, ptr(pmcBuf), pmcBuf.byteLength) === 0) {
      throw new Error("GetProcessMemoryInfo falló");
    }
    const workingSetBytes = Number(pmcView.getBigUint64(16, true));

    const ct = new Uint8Array(8);
    const et = new Uint8Array(8);
    const kt = new Uint8Array(8);
    const ut = new Uint8Array(8);
    if (
      kernel32.symbols.GetProcessTimes(
        handle,
        ptr(ct),
        ptr(et),
        ptr(kt),
        ptr(ut),
      ) === 0
    ) {
      throw new Error("GetProcessTimes falló");
    }

    const ktTicks = new DataView(kt.buffer).getBigUint64(0, true);
    const utTicks = new DataView(ut.buffer).getBigUint64(0, true);

    return {
      rssBytes: workingSetBytes,
      cpuTicks: ktTicks + utTicks,
    };
  } finally {
    kernel32.symbols.CloseHandle(handle);
    kernel32.close();
    psapi.close();
  }
}

async function readProcSample(pid: number): Promise<ProcSample> {
  if (process.platform === "linux") {
    return readLinuxProc(pid);
  }
  if (process.platform === "win32") {
    return readWindowsProc(pid);
  }
  throw new Error(
    `Plataforma no soportada para check-budgets (${process.platform}). ` +
      "Según DP-001, v1.0 cubre únicamente Linux y Windows Tier 1.",
  );
}

async function waitExitedWithTimeout(
  proc: ReturnType<typeof Bun.spawn>,
  timeoutMs: number,
): Promise<number> {
  const timeoutPromise = new Promise<never>((_, reject) => {
    setTimeout(() => reject(new Error(`Timeout esperando fin de --idle-probe (${timeoutMs} ms)`)), timeoutMs);
  });
  return Promise.race([proc.exited, timeoutPromise]);
}

async function measureIdle(binPath: string): Promise<{ rssBytes: number; cpuDelta: bigint }> {
  const proc = Bun.spawn([binPath, "--idle-probe", "7"], {
    stdout: "ignore",
    stderr: "ignore",
  });

  try {
    await Bun.sleep(1500);
    const sample1 = await readProcSample(proc.pid);
    await Bun.sleep(3000);
    const sample2 = await readProcSample(proc.pid);
    await waitExitedWithTimeout(proc, 6000);

    return {
      rssBytes: Math.max(sample1.rssBytes, sample2.rssBytes),
      cpuDelta: sample2.cpuTicks - sample1.cpuTicks,
    };
  } finally {
    if (proc.exitCode === null) {
      proc.kill();
      await proc.exited.catch(() => undefined);
    }
  }
}

async function main(): Promise<number> {
  let args: CliArgs | null;
  try {
    args = parseArgs(Bun.argv.slice(2));
  } catch (err) {
    console.error(`ERROR: ${err instanceof Error ? err.message : String(err)}`);
    return 1;
  }
  if (!args) {
    return 0;
  }

  let sizeBytes: number;
  try {
    const st = statSync(args.binary);
    if (!st.isFile()) {
      console.error(`ERROR: la ruta no corresponde a un archivo regular: ${args.binary}`);
      return 1;
    }
    sizeBytes = st.size;
  } catch {
    console.error(`ERROR: binario no encontrado en ${args.binary}`);
    return 1;
  }

  const { medianMs, p95Ms } = measureColdStartMs(args.binary);
  const { rssBytes, cpuDelta } = await measureIdle(args.binary);

  const sizeMiB = sizeBytes / (1024 * 1024);
  const rssMiB = rssBytes / (1024 * 1024);

  const failures: string[] = [];
  if (sizeBytes >= MAX_BINARY_BYTES) {
    failures.push(`OPT-001 falló: ${sizeBytes} bytes >= ${MAX_BINARY_BYTES}`);
  }
  if (medianMs >= args.maxColdStartMs) {
    failures.push(
      `OPT-002 falló: mediana ${medianMs.toFixed(2)} ms >= ${args.maxColdStartMs.toFixed(2)} ms`,
    );
  }
  if (rssBytes >= MAX_RSS_BYTES) {
    failures.push(`OPT-003 falló: RSS ${rssBytes} bytes >= ${MAX_RSS_BYTES}`);
  }
  if (cpuDelta !== 0n) {
    failures.push(`OPT-004 falló: delta CPU idle = ${cpuDelta.toString()} (esperado 0)`);
  }

  console.log("=== Gates de Presupuesto Brisa ===");
  console.log(`OPT-001 Binario : ${sizeBytes} bytes (${sizeMiB.toFixed(3)} MiB) [limite < 5.000 MiB]`);
  console.log(
    `OPT-002 Arranque: mediana ${medianMs.toFixed(2)} ms | p95 ${p95Ms.toFixed(2)} ms [limite < ${args.maxColdStartMs.toFixed(2)} ms]`,
  );
  console.log(`OPT-003 RSS idle: ${rssBytes} bytes (${rssMiB.toFixed(2)} MiB) [limite < 20.00 MiB]`);
  console.log(`OPT-004 CPU idle: delta=${cpuDelta.toString()} [esperado 0]`);

  if (failures.length > 0) {
    for (const failure of failures) {
      console.error(`FALLO: ${failure}`);
    }
    return 1;
  }

  console.log("OK: todos los presupuestos OPT-001..004 cumplidos");
  return 0;
}

const exitCode = await main();
process.exit(exitCode);
