// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.
// Based on shadcn/ui (https://ui.shadcn.com), Copyright (c) 2023 shadcn, MIT License.

import { cn } from "cn"

function Skeleton({ className, ...props }: React.ComponentProps<"div">) {
  return (
    <div
      data-slot="skeleton"
      className={cn("animate-pulse rounded-md bg-muted", className)}
      {...props}
    />
  )
}

export { Skeleton }
