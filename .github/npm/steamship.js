#!/usr/bin/env node
'use strict';

const { spawn } = require('node:child_process');
const { constants } = require('node:os');
const path = require('node:path');
const { isatty } = require('node:tty');

const systems = {
  'linux x64': 'linux-x64',
  'win32 x64': 'win32-x64',
  'win32 arm64': 'win32-arm64',
  'darwin arm64': 'darwin-arm64',
  'darwin x64': 'darwin-x64',
};

function fail(message) {
  process.stderr.write(`steamship: ${message}\n`);
  process.exitCode = 1;
}

function run() {
  const system = `${process.platform} ${process.arch}`;
  if (!Object.hasOwn(systems, system)) {
    fail(
      `the npm package has no program for ${system}. It runs on x86-64 Linux, x86-64 and arm64 ` +
        'Windows, and arm64 and x86-64 macOS. Use one of those, or build it from source with ' +
        '"cargo install --locked steamship".',
    );
    return;
  }
  const wanted = `@aureliolo/steamship-${systems[system]}`;
  let folder;
  try {
    folder = path.dirname(require.resolve(`${wanted}/package.json`));
  } catch {
    fail(
      `${wanted}, which holds the program for ${system}, is not installed. Install ` +
        '@aureliolo/steamship again, without --omit=optional or --no-optional.',
    );
    return;
  }
  const program = path.join(folder, 'bin', process.platform === 'win32' ? 'steamship.exe' : 'steamship');
  const child = spawn(program, process.argv.slice(2), { stdio: 'inherit' });

  // A terminal signals the program too, and a second SIGINT or SIGHUP would cut its logs off.
  // On Windows, kill() ends the program outright, so the console's own event is left to reach it.
  const terminal = [0, 1, 2].some((stream) => isatty(stream));
  const forwarders = ['SIGINT', 'SIGHUP', 'SIGTERM', 'SIGBREAK'].map((signal) => {
    const forward = () => {
      if (process.platform !== 'win32' && (signal === 'SIGTERM' || !terminal)) {
        child.kill(signal);
      }
    };
    process.on(signal, forward);
    return [signal, forward];
  });

  child.on('error', (error) => fail(`could not start ${program}: ${error.message}`));
  child.on('exit', (code, signal) => {
    for (const [name, forward] of forwarders) {
      process.off(name, forward);
    }
    if (signal) {
      process.exitCode = 128 + constants.signals[signal];
      process.kill(process.pid, signal);
    } else {
      process.exitCode = code;
    }
  });
}

run();
