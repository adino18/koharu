import type { Modifier } from '@dnd-kit/core'

/** A drag's chip below and right of the pointer, as a system drag image sits, rather than over
 * its row's place, so the row under the pointer stays readable. */
export const besidePointer: Modifier = ({ transform, activatorEvent, activeNodeRect }) =>
  activatorEvent instanceof PointerEvent && activeNodeRect
    ? {
        ...transform,
        x: transform.x + activatorEvent.clientX - activeNodeRect.left + 12,
        y: transform.y + activatorEvent.clientY - activeNodeRect.top + 12,
      }
    : transform
