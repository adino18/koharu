'use client'

import { create } from 'zustand'
import { persist } from 'zustand/middleware'

import type { EntryKind, LibraryEntry } from '@koharu/ipc/protocol'

interface LibraryState {
  /** The folder the start view shows, by its name, which can be a location's; none shows each
   * location over its own first level. */
  folder: string | null
  /** The names turned from how they start: the locations folded up, and the folders unfolded. */
  turned: string[]
}

/** Where the start view is in the library, which outlasts it while a project is open, and what's
 * unfolded there, which outlasts a launch. */
export const useLibrary = create<LibraryState>()(
  persist((): LibraryState => ({ folder: null, turned: [] }), {
    name: 'koharu.library',
    partialize: ({ turned }) => ({ turned }),
  }),
)

/** The location `name` is in, by its own name: what comes up to the `:`, as a folder or project
 * is named by its path in its location, and nothing for Koharu's own projects folder. */
export function locationOf(name: string): string {
  return name.slice(0, name.indexOf(':') + 1)
}

/** A name's last part. */
export function titleOf(name: string): string {
  return name.slice(Math.max(name.lastIndexOf('/'), name.indexOf(':')) + 1)
}

/** The folder that holds `name`, which is its location when no other does. */
export function folderOf(name: string): string {
  return name.slice(0, Math.max(locationOf(name).length, name.lastIndexOf('/')))
}

/** Whether `name` is somewhere in `folder`. */
export function isWithin(name: string, folder: string): boolean {
  return folder === locationOf(folder)
    ? name !== folder && locationOf(name) === folder
    : name.startsWith(`${folder}/`)
}

/** Whether `entry` can move into `folder`: not where it already is, nor into itself. */
export function canMove(entry: LibraryEntry, folder: string): boolean {
  if (folderOf(entry.name) === folder) return false
  return entry.kind === 'project' || (folder !== entry.name && !isWithin(folder, entry.name))
}

/** Whether what's in `name` is listed under it: a location starts unfolded, and a folder doesn't. */
export function isUnfolded(turned: string[], name: string): boolean {
  return turned.includes(name) !== (name === locationOf(name))
}

export function setUnfolded(name: string, unfolded: boolean): void {
  useLibrary.setState(({ turned }) => {
    const rest = turned.filter((other) => other !== name)
    return { turned: unfolded === isUnfolded([], name) ? rest : [...rest, name] }
  })
}

/** Whether the project `project` is the one named `name`, or in the folder that is. */
export function isAt(project: string, kind: EntryKind, name: string): boolean {
  return kind === 'folder' ? isWithin(project, name) : project === name
}
