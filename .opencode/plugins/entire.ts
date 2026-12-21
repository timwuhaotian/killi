





// Do not edit manually — changes will be overwritten on next install.
import { spawn, spawnSync } from "node:child_process"
import type { Plugin } from "@opencode-ai/plugin"

export const EntirePlugin: Plugin = async ({ directory }) => {

  const seenUserMessages = new Set<string>()

  let currentSessionID: string | null = null

  let currentModel: string | null = null

  const messageStore = new Map<string, any>()


  let pendingInjection: string | null = null








  const childSessions = new Set<string>()




  const rootOf = new Map<string, string>()


  const parentOf = new Map<string, string>()







  const announcedTasks = new Set<string>()





  const taskStartedAt = new Map<string, number>()


  const liveTasks = new Map<string, Record<string, unknown>>()


  const partCallID = new Map<string, string>()



  const stoppedBeforeStart = new Set<string>()


  const stoppedOnError = new Set<string>()






  const backgroundTasks = new Map<string, Record<string, unknown>[]>()



  const busySessions = new Set<string>()



  const drainAtIdle = new Set<string>()







  function hookCmd(hookName: string): string[] {
    return ["sh", "-c", `if ! command -v entire >/dev/null 2>&1; then exit 0; fi; exec entire hooks opencode ${hookName}`]
  }





  async function callHook(hookName: string, payload: Record<string, unknown>) {
    try {
      const json = JSON.stringify(payload)
      const [cmd, ...args] = hookCmd(hookName)
      await new Promise<void>((resolve) => {
        const proc = spawn(cmd, args, {
          cwd: directory,
          stdio: ["pipe", "ignore", "ignore"],
        })
        proc.on("error", () => resolve())
        proc.on("close", () => resolve())
        proc.stdin?.end(json + "\n")
      })
    } catch {

    }
  }







  function callHookSync(hookName: string, payload: Record<string, unknown>) {
    try {
      const json = JSON.stringify(payload)
      const [cmd, ...args] = hookCmd(hookName)
      spawnSync(cmd, args, {
        cwd: directory,
        input: json + "\n",
        stdio: ["pipe", "ignore", "ignore"],
      })
    } catch {

    }
  }



  function parseInjectedContext(stdout: string): string | null {
    if (!stdout) return null
    for (const line of stdout.split("\n")) {
      const trimmed = line.trim()
      if (!trimmed.startsWith("{")) continue
      try {
        const parsed = JSON.parse(trimmed) as { inject_context?: unknown }
        if (typeof parsed.inject_context === "string" && parsed.inject_context.length > 0) {
          return parsed.inject_context
        }
      } catch {

      }
    }
    return null
  }





  function fireTurnStart(payload: Record<string, unknown>) {
    try {
      const json = JSON.stringify(payload)
      const [cmd, ...args] = hookCmd("turn-start")
      const proc = spawnSync(cmd, args, {
        cwd: directory,
        input: json + "\n",
        encoding: "utf8",
        stdio: ["pipe", "pipe", "ignore"],
      })
      const out = typeof proc.stdout === "string" ? proc.stdout : ""
      const injected = parseInjectedContext(out)
      if (injected) pendingInjection = injected
    } catch {

    }
  }


  function trackChild(childID: string, parentID: string) {
    childSessions.add(childID)
    if (!rootOf.has(childID)) rootOf.set(childID, rootOf.get(parentID) ?? parentID)
    if (!parentOf.has(childID)) parentOf.set(childID, parentID)
  }



  function callKey(sessionID: string, hookKey: string): string {
    return sessionID + "\0" + hookKey
  }


  function topLevelSession(sessionID: string): string {
    return rootOf.get(sessionID) ?? sessionID
  }







  function announceTask(part: any) {
    if (!(part?.type === "tool" && part.tool === "task" && part.callID &&
          part.state?.status === "running" && part.state?.metadata?.sessionId)) return
    const sessionID = part.sessionID ?? currentSessionID
    if (!sessionID) return
    const key = callKey(sessionID, part.callID)
    const partKey = callKey(sessionID, part.id)
    if (announcedTasks.has(key)) return
    announcedTasks.add(key)
    trackChild(part.state.metadata.sessionId, sessionID)


    const startedAt = taskStartedAt.get(key) ?? taskStartedAt.get(partKey) ?? part.state?.time?.start ?? 0
    if (stoppedBeforeStart.delete(key) || stoppedBeforeStart.delete(partKey)) {
      forgetTaskKeys(part, sessionID)
      return
    }
    const payload = {
      session_id: topLevelSession(sessionID),
      tool_use_id: part.callID,
      subagent_id: part.state.metadata.sessionId,
      subagent_type: part.state?.input?.subagent_type ?? "",
      task_description: part.state?.input?.description ?? "",
      started_at: startedAt,
    }
    liveTasks.set(key, payload)
    if (part.id) partCallID.set(partKey, key)
    callHookSync("subagent-start", payload)
  }


  function announcedKey(key: string): string {
    return partCallID.get(key) ?? key
  }



  function takeLiveTask(key: string): Record<string, unknown> | undefined {
    const announced = announcedKey(key)
    partCallID.delete(key)
    const payload = liveTasks.get(announced)
    liveTasks.delete(announced)
    return payload
  }

  function forgetTaskKeys(part: any, sessionID: string) {
    taskStartedAt.delete(callKey(sessionID, part.callID))
    if (part.id) taskStartedAt.delete(callKey(sessionID, part.id))
  }






  function stopFailedTask(part: any) {
    if (!(part?.type === "tool" && part.tool === "task" && part.callID &&
          part.state?.status === "error")) return
    const sessionID = part.sessionID ?? currentSessionID ?? ""
    const key = callKey(sessionID, part.callID)
    const partKey = callKey(sessionID, part.id)
    const payload = takeLiveTask(key)
    forgetTaskKeys(part, sessionID)
    stoppedBeforeStart.delete(key)
    if (part.id) {
      partCallID.delete(partKey)
      stoppedBeforeStart.delete(partKey)
    }
    if (!payload) return
    stoppedOnError.add(key)
    if (part.id) stoppedOnError.add(partKey)
    callHookSync("subagent-stop", payload)
  }





  function finishBackgroundTask(childID: string) {
    const payloads = backgroundTasks.get(childID)
    const payload = payloads?.shift()
    if (!payload) return
    if (payloads.length === 0) backgroundTasks.delete(childID)
    callHookSync("subagent-stop", payload)
  }





  function drainBackgroundTasks(childID: string) {
    const payloads = backgroundTasks.get(childID)
    if (!payloads) return
    backgroundTasks.delete(childID)
    for (const payload of payloads) callHookSync("subagent-stop", payload)
  }



  const backgroundResult = /^<task id="([^"]+)" state="(completed|error)">/




  function backgroundSessionAborted(sessionID: string) {
    const targets = [sessionID]
    for (const [childID, parentID] of parentOf) if (parentID === sessionID) targets.push(childID)
    for (const target of targets) {
      if (!backgroundTasks.has(target)) continue
      if (busySessions.has(target)) drainAtIdle.add(target)
      else drainBackgroundTasks(target)
    }
  }

  function resetSessionTracking(sessionID: string) {
    if (currentSessionID === sessionID) {
      return false
    }
    seenUserMessages.clear()
    messageStore.clear()
    currentModel = null
    currentSessionID = sessionID


    pendingInjection = null
    return true
  }

  return {


    "experimental.chat.system.transform": async (input: { sessionID?: string }, output: { system: string[] }) => {
      if (input?.sessionID && childSessions.has(input.sessionID)) return
      if (pendingInjection && Array.isArray(output.system)) {
        output.system.push(pendingInjection)
        pendingInjection = null
      }
    },


    "tool.execute.before": async (input) => {
      try {
        if (input.tool !== "task") return
        const key = callKey(input.sessionID, input.callID)



        announcedTasks.delete(key)
        stoppedBeforeStart.delete(key)
        stoppedOnError.delete(key)
        taskStartedAt.set(key, Date.now())
      } catch {

      }
    },






    "tool.execute.after": async (input, output) => {
      try {
        if (input.tool !== "task") return
        const key = callKey(input.sessionID, input.callID)
        const announced = takeLiveTask(key)
        if (stoppedOnError.delete(key) && !announced) {

          taskStartedAt.delete(key)
          return
        }


        const childID = output?.metadata?.sessionId ?? announced?.subagent_id
        if (!childID) {
          taskStartedAt.delete(key)
          return
        }
        trackChild(childID, input.sessionID)
        const startedAt = taskStartedAt.get(key) ?? 0
        taskStartedAt.delete(key)
        if (!announced) stoppedBeforeStart.add(key)


        const payload = announced ?? {
          session_id: topLevelSession(input.sessionID),
          tool_use_id: input.callID,
          subagent_id: childID,
          subagent_type: input.args?.subagent_type ?? "",
          task_description: input.args?.description ?? "",
          started_at: startedAt,
        }
        if (output?.metadata?.background === true) {
          backgroundTasks.set(childID, [...(backgroundTasks.get(childID) ?? []), payload])
          return
        }
        callHookSync("subagent-stop", payload)
      } catch {

      }
    },
    event: async ({ event }) => {
      try {
        const props = (event as any).properties
        const info = props?.info
        if (event.type.startsWith("session.") && info?.parentID && info?.id) trackChild(info.id, info.parentID)
        if (event.type === "message.part.updated") {
          announceTask(props?.part)
          stopFailedTask(props?.part)
          const part = props?.part


          const sid = part?.sessionID
          const tracked = sid === currentSessionID || childSessions.has(sid) || [...parentOf.values()].includes(sid)
          if (tracked && part?.type === "text" && part.synthetic === true && typeof part.text === "string") {
            const result = backgroundResult.exec(part.text)
            if (result) drainBackgroundTasks(result[1])
          }
        }


        if (event.type === "session.error" && props?.error?.name === "MessageAbortedError" && props?.sessionID) {
          backgroundSessionAborted(props.sessionID)
        }
        if (event.type === "message.updated" && info?.error?.name === "MessageAbortedError" && info?.sessionID) {
          backgroundSessionAborted(info.sessionID)
        }
        if (event.type === "session.status" && props?.sessionID) {
          if (props?.status?.type !== "idle") busySessions.add(props.sessionID)
          else if (busySessions.delete(props.sessionID)) {
            if (drainAtIdle.delete(props.sessionID)) drainBackgroundTasks(props.sessionID)
            else finishBackgroundTask(props.sessionID)
          }
        }
        const eventSessionID: string | undefined =
          props?.sessionID ?? info?.sessionID ?? info?.id ?? props?.part?.sessionID
        if (eventSessionID && childSessions.has(eventSessionID)) return
        switch (event.type) {
          case "session.created": {
            const session = info
            if (!session?.id) break

            if (resetSessionTracking(session.id)) {
              await callHook("session-start", {
                session_id: session.id,
              })
            }
            break
          }

          case "message.updated": {
            const msg = info
            if (!msg) break

            if (msg.sessionID && resetSessionTracking(msg.sessionID)) {
              callHookSync("session-start", {
                session_id: msg.sessionID,
              })
            }


            messageStore.set(msg.id, msg)

            if (msg.role === "assistant" && msg.modelID) {
              currentModel = msg.modelID
            }




            if (msg.role === "user" && !seenUserMessages.has(msg.id)) {
              seenUserMessages.add(msg.id)
              const sessionID = msg.sessionID ?? currentSessionID
              if (sessionID) {
                fireTurnStart({
                  session_id: sessionID,
                  prompt: "",
                  model: currentModel ?? "",
                })
              }
            }
            break
          }

          case "message.part.updated": {
            const part = props?.part
            if (!part?.messageID) break


            const msg = messageStore.get(part.messageID)
            if (msg?.role === "user" && part.type === "text" && !seenUserMessages.has(msg.id)) {
              seenUserMessages.add(msg.id)
              const sessionID = msg.sessionID ?? currentSessionID
              if (sessionID) {



                fireTurnStart({
                  session_id: sessionID,
                  prompt: part.synthetic === true ? "" : (part.text ?? ""),
                  model: currentModel ?? "",
                })
              }
            }

            break
          }

          case "session.status": {


            if (props?.status?.type !== "idle") break
            const sessionID = props?.sessionID ?? currentSessionID
            if (!sessionID) break


            callHookSync("turn-end", {
              session_id: sessionID,
              model: currentModel ?? "",
            })
            break
          }

          case "session.compacted": {
            const sessionID = props?.sessionID
            if (!sessionID) break
            await callHook("compaction", {
              session_id: sessionID,
            })
            break
          }

          case "session.deleted": {
            const session = info
            if (!session?.id) break
            seenUserMessages.clear()
            messageStore.clear()
            currentSessionID = null
            pendingInjection = null





            callHookSync("session-end", {
              session_id: session.id,
            })
            break
          }

          case "server.instance.disposed": {



            if (!currentSessionID) break
            const sessionID = currentSessionID
            seenUserMessages.clear()
            messageStore.clear()
            currentSessionID = null
            pendingInjection = null
            childSessions.clear()
            rootOf.clear()
            parentOf.clear()
            announcedTasks.clear()
            taskStartedAt.clear()
            liveTasks.clear()
            partCallID.clear()
            stoppedBeforeStart.clear()
            stoppedOnError.clear()


            backgroundTasks.clear()
            busySessions.clear()
            drainAtIdle.clear()

            callHookSync("session-end", {
              session_id: sessionID,
            })
            break
          }
        }
      } catch {

      }
    },
  }
}
