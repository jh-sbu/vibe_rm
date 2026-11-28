; autotest32: autotest31's SwingTiming again (plans/combat-ai.md step 4).
; autotest31 read IsAttacking's rises as swings, but the flag holds across
; swings chained one after another (up to most of 30 s at Offensive 1).
; Here the swings are the blows the target takes (OnHit on its logger) and
; the attacker's own attack events (weaponSwing, preHitFrame, HitFrame,
; attackStop, on its logger), to compare with our SWING_TIME (1.1 s) and
; cooldowns (SWING_TIME + U(0.3, 1.4)).

String Function TestPensEnter()
    GoPens()
    return "in the booth: interior " + Player.IsInInterior() + ", z above the pens " + Num(Player.GetPositionZ() - Pen4.GetPositionZ()) + "\n"
EndFunction

; A level 1 swordsman of our timid style (Offensive Mult 0.25; pens 0-2),
; of our keen style (1; pens 3-5) or of no style of its own (pens 6-8)
; attacks an unarmed level 1 NPC held by SetRestrained, for 30 s. Per pen:
; the blows the target took (and how many were power attacks), each
; attack event of the attacker, and the stretches IsAttacking held (read
; every 0.05 s), each with its count, first time and gaps (s from the
; fight's start).
String Function TestSwingTiming()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    Bool[] attacking = new Bool[9]
    Int[] stretches = new Int[9]
    Float[] startAt = new Float[9]
    Float[] heldSum = new Float[9]
    Int i = 0
    While i < 9
        If i < 3
            a[i] = SpawnPen(SwingTimidBase, i, 0.0, -100.0)
        ElseIf i < 6
            a[i] = SpawnPen(SwingKeenBase, i, 0.0, -100.0)
        Else
            a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        EndIf
        o[i] = SpawnPen(LowLoggedBase, i, 0.0, 50.0)
        Tough(a[i])
        Tough(o[i])
        o[i].SetRestrained(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 9
        (a[i] as VrmAt21ActorLog).WatchSwings()
        (a[i] as VrmAt21ActorLog).MarkTimes()
        (o[i] as VrmAt21ActorLog).MarkTimes()
        a[i].StartCombat(o[i])
        i += 1
    EndWhile
    Float t0 = Now()
    While Now() - t0 < 30.0
        Float t = Now() - t0
        i = 0
        While i < 9
            Bool now = a[i].GetAnimationVariableBool("IsAttacking")
            If now && !attacking[i]
                stretches[i] = stretches[i] + 1
                startAt[i] = t
            ElseIf !now && attacking[i]
                heldSum[i] = heldSum[i] + (t - startAt[i])
            EndIf
            attacking[i] = now
            i += 1
        EndWhile
        Utility.Wait(0.05)
    EndWhile
    String r = "a swordsman against a restrained unarmed NPC, 30 s; count, first at, gaps mean (least to most): first gaps, in s:\n"
    i = 0
    While i < 9
        String setup = "Offensive 0.25"
        If i >= 6
            setup = "no style"
        ElseIf i >= 3
            setup = "Offensive 1"
        EndIf
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        VrmAt21ActorLog ol = o[i] as VrmAt21ActorLog
        r += "  pen " + i + " (" + setup + "): blows " + ol.Times(0) + "; power " + ol.Times(1) + "; IsAttacking " + stretches[i] + " stretches"
        If stretches[i] > 0
            r += " " + Num(heldSum[i] / stretches[i]) + " each"
        EndIf
        r += "\n    weaponSwing " + al.Times(2) + "; preHitFrame " + al.Times(3) + "; HitFrame " + al.Times(4) + "; attackStop " + al.Times(5) + "\n"
        i += 1
    EndWhile
    i = 0
    While i < 9
        a[i].StopCombat()
        o[i].StopCombat()
        Gone(a[i])
        Gone(o[i])
        i += 1
    EndWhile
    return r
EndFunction
