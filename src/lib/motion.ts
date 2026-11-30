import type { Transition } from "motion/react";

export const EASE_APPLE = [0.22, 1, 0.36, 1] as const;

export const SPRING_SNAPPY: Transition = {
  type: "spring",
  stiffness: 520,
  damping: 38,
  mass: 0.9,
};

export const SPRING_GENTLE: Transition = {
  type: "spring",
  stiffness: 380,
  damping: 34,
  mass: 1,
};

export const SPRING_TACTILE: Transition = {
  type: "spring",
  stiffness: 600,
  damping: 28,
};

export const TRANSITION_FAST: Transition = {
  duration: 0.14,
  ease: EASE_APPLE,
};

export const TRANSITION_BASE: Transition = {
  duration: 0.2,
  ease: EASE_APPLE,
};
