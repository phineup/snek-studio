// Copyright (c) 2026 Phineup. All rights reserved. Proprietary; see LICENSE.
// Based on shadcn/ui (https://ui.shadcn.com), Copyright (c) 2023 shadcn, MIT License.

import { cn } from "cn"
import { Loader2Icon } from "lucide-react"

function Spinner({ className, ...props }: React.ComponentProps<"svg">) {
  return (
    <Loader2Icon data-slot="spinner" role="status" aria-label="Loading" className={cn("size-4 animate-spin", className)} {...props} />
  )
}

export { Spinner }
