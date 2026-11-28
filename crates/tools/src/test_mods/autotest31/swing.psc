; autotest31: swing timing (plans/combat-ai.md step 0), to compare with our
; SWING_TIME (1.1 s) and cooldowns (SWING_TIME + U(0.3, 1.4)).

; swing timing: a level 1 swordsman of our timid style (Offensive Mult
; 0.25; pens 0-3), of our keen style (1.0; pens 4-7), or of no style of
; its own (pen 8), attacks an unarmed level 1 NPC held by SetRestrained.
; IsAttacking read every 0.05 s for 30 s: swings (rises), how long each
; lasts, and the gaps between one swing's start and the next.
String Function TestSwingTiming()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    Bool[] attacking = new Bool[9]
    Int[] swings = new Int[9]
    Float[] startAt = new Float[9]
    Float[] firstAt = new Float[9]
    Float[] gapSum = new Float[9]
    Float[] gapMin = new Float[9]
    Float[] gapMax = new Float[9]
    Float[] lenSum = new Float[9]
    Int[] lens = new Int[9]
    String[] gaps = new String[9]
    Int i = 0
    While i < 9
        If i < 4
            a[i] = SpawnPen(SwingTimidBase, i, 0.0, -100.0)
        ElseIf i < 8
            a[i] = SpawnPen(SwingKeenBase, i, 0.0, -100.0)
        Else
            a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        EndIf
        o[i] = SpawnPen(LowLoggedBase, i, 0.0, 50.0)
        Tough(a[i])
        Tough(o[i])
        o[i].SetRestrained(true)
        gapMin[i] = 1000.0
        firstAt[i] = -1.0
        gaps[i] = ""
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 9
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
                If swings[i] > 0
                    Float gap = t - startAt[i]
                    gapSum[i] = gapSum[i] + gap
                    If gap < gapMin[i]
                        gapMin[i] = gap
                    EndIf
                    If gap > gapMax[i]
                        gapMax[i] = gap
                    EndIf
                    If swings[i] <= 6
                        gaps[i] = gaps[i] + " " + Num(gap)
                    EndIf
                EndIf
                If swings[i] == 0
                    firstAt[i] = t
                EndIf
                swings[i] = swings[i] + 1
                startAt[i] = t
            ElseIf !now && attacking[i]
                lenSum[i] = lenSum[i] + (t - startAt[i])
                lens[i] = lens[i] + 1
            EndIf
            attacking[i] = now
            i += 1
        EndWhile
        Utility.Wait(0.05)
    EndWhile
    String r = "a swordsman against a restrained unarmed NPC; swings (IsAttacking rises) in 30 s, s:\n"
    i = 0
    While i < 9
        String setup = "Offensive 0.25"
        If i == 8
            setup = "no style"
        ElseIf i >= 4
            setup = "Offensive 1"
        EndIf
        r += "  pen " + i + " (" + setup + "): " + swings[i] + " swings"
        If lens[i] > 0
            r += ", each " + Num(lenSum[i] / lens[i])
        EndIf
        If swings[i] > 1
            r += "; start to start mean " + Num(gapSum[i] / (swings[i] - 1)) + ", " + Num(gapMin[i]) + " to " + Num(gapMax[i]) + "; first:" + gaps[i]
        EndIf
        r += "; the first at " + Num(firstAt[i]) + "\n"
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
    SweepPens(IronSword)
    return r
EndFunction
