; autotest33: swing pauses by Offensive Mult. autotest32: at Offensive 1
; swings followed one another 1.06 to 1.11 s apart, no pause; at 0.25 the
; mean pause was 0.25 to 0.9 s, often none; power attacks 0 of 81 at 1, 4
; of 135 at 0.25. pens25 and pens3d's keen pens kept the 1.08 s rhythm but
; had an occasional longer gap (in about half the pens). Whether the pause
; is a chance to chain a swing into the next (gaps at one swing's length
; plus a long tail) or a delay drawn each time (gaps spread out) shows in
; the gaps' distribution. A level 1 swordsman of Offensive Mult 0, 0.25,
; 0.5, 0.75 or 1 (pen % 5; pen 25 keen too: six keen pens across the cube,
; the controls) attacks an unarmed level 1 NPC held by SetRestrained, for
; 40 s. Per pen: blows taken and their gaps (target's logger), the gaps by
; size, power attacks.
Float Function SwingOffensive(Int i)
    Int m = i % 5
    If i == 25
        m = 4
    EndIf
    return m * 0.25
EndFunction

ActorBase Function SwingBase(Int i)
    Float off = SwingOffensive(i)
    If off < 0.1
        return SwingOff0Base
    ElseIf off < 0.3
        return SwingTimidBase
    ElseIf off < 0.6
        return SwingOff50Base
    ElseIf off < 0.8
        return SwingOff75Base
    EndIf
    return SwingKeenBase
EndFunction

String Function TestSwing()
    Actor[] a = new Actor[26]
    Actor[] o = new Actor[26]
    Int i = 0
    While i < 26
        a[i] = SpawnPen(SwingBase(i), i, 0.0, -100.0)
        o[i] = SpawnPen(LowLoggedBase, i, 0.0, 50.0)
        Tough(a[i])
        Tough(o[i])
        o[i].SetRestrained(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        (a[i] as VrmAt21ActorLog).WatchSwings()
        (a[i] as VrmAt21ActorLog).MarkTimes()
        (o[i] as VrmAt21ActorLog).MarkTimes()
        a[i].StartCombat(o[i])
        i += 1
    EndWhile
    Utility.Wait(40.0)
    String head = "a swordsman against a restrained unarmed NPC, 40 s; blows: count, first at, gaps mean (least to most): first gaps; gaps <1.0/1.0-1.15/1.15-1.5/1.5-2/2-3/3-5/5+ s; power attacks:\n"
    String r = head
    SwingPage2 = "(the swing test's second page) " + head
    i = 0
    While i < 26
        VrmAt21ActorLog ol = o[i] as VrmAt21ActorLog
        String line = "  " + Where(i) + " off " + Num(SwingOffensive(i)) + ": blows " + ol.Times(0) + "; bins " + ol.BlowGapBins() + "; power " + ol.Times(1) + "\n"
        If i < 13
            r += line
        Else
            SwingPage2 += line
        EndIf
        i += 1
    EndWhile
    i = 0
    While i < 26
        a[i].StopCombat()
        o[i].StopCombat()
        Gone(a[i])
        Gone(o[i])
        i += 1
    EndWhile
    SweepPens(IronSword, 26)
    return r
EndFunction

String Function TestSwingMore()
    return SwingPage2
EndFunction
