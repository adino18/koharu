'use client'

import { create } from 'zustand'

import type { EntryKind, LibraryEntry } from '@koharu/ipc/protocol'

interface LibraryState {
  /** The folder the start view shows, by its name; the library itself when empty. */
  folder: string
}

/** Where the start view is in the library, which outlasts it while a project is open. */
export const useLibrary = create<LibraryState>()(() => ({ folder: '' }))

/** A name's last part: a folder or project is named by its path in the library. */
export function titleOf(name: string): string {
  return name.slice(name.lastIndexOf('/') + 1)
}

/** The folder that holds `name`. */
export function folderOf(name: string): string {
  return name.slice(0, Math.max(0, name.lastIndexOf('/')))
}

/** Whether `name` is somewhere in `folder`. */
export function isWithin(name: string, folder: string): boolean {
  return folder === '' || name.startsWith(`${folder}/`)
}

/** Whether `entry` can move into `folder`: not where it already is, nor into itself. */
export function canMove(entry: LibraryEntry, folder: string): boolean {
  if (folderOf(entry.name) === folder) return false
  return entry.kind === 'project' || (folder !== entry.name && !isWithin(folder, entry.name))
}

/** Whether the project `project` is the one named `name`, or in the folder that is. */
export function isAt(project: string, kind: EntryKind, name: string): boolean {
  return kind === 'folder' ? isWithin(project, name) : project === name
}
