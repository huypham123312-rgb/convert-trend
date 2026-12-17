import { existsSync, mkdtempSync, readFileSync, readdirSync, renameSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'

const root = fileURLToPath(new URL('../', import.meta.url))
const dist = join(root, 'dist')

function sameAssets(generatedDir, currentDir) {
  const generated = readdirSync(generatedDir, { withFileTypes: true })
  const current = new Map(readdirSync(currentDir, { withFileTypes: true }).map(entry => [entry.name, entry]))
  return generated.length === current.size && generated.every(entry => {
    const existing = current.get(entry.name)
    if (!existing) return false
    const generatedPath = join(generatedDir, entry.name)
    const currentPath = join(currentDir, entry.name)
    if (entry.isDirectory()) return existing.isDirectory() && sameAssets(generatedPath, currentPath)
    return entry.isFile() && existing.isFile() && readFileSync(generatedPath).equals(readFileSync(currentPath))
  })
}

// Cargo tracks the mtimes of the assets embedded by Tauri. Build a fresh tree
// so a failed Vite build or identical output leaves those inputs untouched.
const staging = mkdtempSync(join(root, '.vertex-assets-'))
const next = join(staging, 'dist')
try {
  await build({ root, build: { outDir: next } })
  if (!existsSync(dist)) {
    renameSync(next, dist)
  } else if (sameAssets(next, dist)) {
    console.log('Embedded frontend assets unchanged.')
  } else {
    // Replace the entire generated tree, including obsolete hashed chunks.
    const previous = join(staging, 'previous')
    renameSync(dist, previous)
    try {
      renameSync(next, dist)
    } catch (error) {
      renameSync(previous, dist)
      throw error
    }
  }
} finally {
  rmSync(staging, { recursive: true, force: true })
}
