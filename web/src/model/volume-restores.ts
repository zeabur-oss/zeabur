// The stored backups of a disk: which can be restored now, and what keeps the rest from it.
import type { Schemas } from "@/api/client"

type Snapshot = Schemas.VolumeSnapshot

/** Backups in one place a restore can't read from yet. */
export interface EarlierPlace {
  place: string
  snapshots: Snapshot[]
}

export interface StoredBackups {
  restorable: Snapshot[]
  earlier: EarlierPlace[]
  /** The Secret with the keys of a disk's stopped backups, when it is known to be gone. */
  keysGone?: string
}

export function storedBackups(read: Schemas.VolumeRestores): StoredBackups {
  const present = read.snapshots.filter((s) => !s.elsewhere)
  const gone = !read.schedule && read.keys?.exists === false ? read.keys.secret : undefined
  return {
    restorable: !read.error && gone === undefined ? present : [],
    earlier: earlierPlaces(read.snapshots.filter((s) => s.elsewhere)),
    keysGone: present.length > 0 ? gone : undefined,
  }
}

function earlierPlaces(snapshots: Snapshot[]): EarlierPlace[] {
  const places = new Map<string, Snapshot[]>()
  for (const s of snapshots) places.set(s.repository, [...(places.get(s.repository) ?? []), s])
  return [...places].map(([repository, found]) => ({
    place: placeOf(repository),
    snapshots: found,
  }))
}

/** A restic repository as a person writes its address: `s3.example.com/backups`. */
export const placeOf = (repository: string) => repository.replace(/^s3:(https?:\/\/)?/, "")
