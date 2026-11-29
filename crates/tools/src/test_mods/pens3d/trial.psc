; test-mod pens3d: whether 26 pens in a 3 x 3 x 3 cube, 3500 apart every
; way, the player's booth in the middle slot, give readings as good as
; the 3 x 3. pens25 (research/pens25.md) found pens 3500 apart isolated,
; but its corners, 9960 from the player, didn't fight; here the farthest
; (the cube's corners) are about 6060 off, inside the 7903 that fought.
; Readings SE gave steadily are repeated in every pen and compared across
; them: a keen swordsman's swings (1.06 to 1.11 s apart) and a disarmed
; fighter's dagger (2.72 to 2.87 s). They are timed by each actor's own
; logger, not by this script's polling; how much this script lags, and
; the frame time, are read beside them.

; Pages kept for the tests that only report a second page.
String SwingPage2 = ""
String RearmPage2 = ""

; The seconds a frame takes, about: 60 of the shortest waits.
Float Function FrameTime()
    Float t0 = Now()
    Int k = 0
    While k < 60
        Utility.Wait(0.001)
        k += 1
    EndWhile
    return (Now() - t0) / 60.0
EndFunction

; How long this script's Wait(0.05) takes, about, over 2 s.
Float Function PollPeriod()
    Float t0 = Now()
    Int k = 0
    While Now() - t0 < 2.0
        Utility.Wait(0.05)
        k += 1
    EndWhile
    return (Now() - t0) / k
EndFunction

; Pen i's slot in the cube: 0 to 26, the booth's (13) skipped.
Int Function Slot(Int i)
    If i >= 13
        return i + 1
    EndIf
    return i
EndFunction

; A pen's place: its layer (0 the bottom), row and column (0 to 2 from the
; south-west), and how far the player is from its centre.
String Function Where(Int i)
    Int k = Slot(i)
    return "pen " + i + " (layer " + (k / 9) + ", row " + (k % 9 / 3) + ", col " + (k % 3) + ", " + Math.Floor(Player.GetDistance(Pen(i))) + " off)"
EndFunction

; Whether pen i is a fighting pen of the isolation test's checkerboard: its
; layer, row and column add up to an even number (the corners and the
; faces' middles, 14); the others (the edges' middles, 12) hold watchers,
; each with fights on four of its sides.
Bool Function FightPen(Int i)
    Int k = Slot(i)
    return (k / 9 + k % 9 / 3 + k % 3) % 2 == 0
EndFunction

String Function TestPensEnter()
    GoPens()
    Float nearest = 100000.0
    Float farthest = 0.0
    Int i = 0
    While i < 26
        Float d = Player.GetDistance(Pen(i))
        If d < nearest
            nearest = d
        EndIf
        If d > farthest
            farthest = d
        EndIf
        i += 1
    EndWhile
    return "in the booth: interior " + Player.IsInInterior() + ", z above the middle layer's pens " + Num(Player.GetPositionZ() - Pen(12).GetPositionZ()) + "; the pens " + Num(nearest) + " to " + Num(farthest) + " off; a frame " + Num(FrameTime()) + " s, this script's Wait(0.05) " + Num(PollPeriod()) + " s, nothing placed\n"
EndFunction

; swing: in every pen a level 1 swordsman of our keen style (Offensive
; Mult 1) attacks an unarmed level 1 NPC held by SetRestrained, 150 off,
; for 20 s (autotest32's pens 3-5: 27 blows in 30 s, 1.06 to 1.11 s
; apart, in each). Per pen: whether it was placed in its pen, the blows
; the target took (its logger) and the attacker's HitFrames (its logger),
; each count, first at, gaps mean (least to most): first gaps. Two pages.
String Function TestSwing()
    Actor[] a = new Actor[26]
    Actor[] o = new Actor[26]
    Bool[] placed = new Bool[26]
    Int i = 0
    While i < 26
        a[i] = SpawnPen(SwingKeenBase, i, 0.0, -100.0)
        o[i] = SpawnPen(LowLoggedBase, i, 0.0, 50.0)
        Tough(a[i])
        Tough(o[i])
        o[i].SetRestrained(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        placed[i] = a[i].GetDistance(Pen(i)) < 200.0 && o[i].GetDistance(Pen(i)) < 200.0 && a[i].Is3DLoaded()
        (a[i] as VrmAt21ActorLog).WatchSwings()
        (a[i] as VrmAt21ActorLog).MarkTimes()
        (o[i] as VrmAt21ActorLog).MarkTimes()
        a[i].StartCombat(o[i])
        i += 1
    EndWhile
    Float t0 = Now()
    Utility.Wait(6.0)
    Float frame = FrameTime()
    Float poll = PollPeriod()
    While Now() - t0 < 20.0
        Utility.Wait(0.5)
    EndWhile
    String head = "keen swordsmen against restrained unarmed NPCs, 20 s; during it a frame " + Num(frame) + " s, this script's Wait(0.05) " + Num(poll) + " s; count, first at, gaps mean (least to most): first gaps:\n"
    String r = head
    SwingPage2 = "(the swing test's second page) " + head
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        VrmAt21ActorLog ol = o[i] as VrmAt21ActorLog
        String line = "  " + Where(i) + ": placed " + placed[i] + "; blows " + ol.Times(0) + "; HitFrame " + al.Times(4) + "\n"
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
    return r
EndFunction

String Function TestSwingMore()
    return SwingPage2
EndFunction

; rearm: in every pen a level 1 swordsman carrying a dagger fights a level
; 1 swordsman held by SetDontMove; at its first swing (its logger's
; weaponSwing) our Disarm is cast at it by the opponent, again at a later
; swing if the sword stays (three tries at most). Its logger times the
; cast, the sword's unequip and the next weapon's equip (autotest31's
; held pens: the dagger 2.73 to 2.87 s after the disarm). Two pages.
String Function TestRearm()
    Actor[] a = new Actor[26]
    Actor[] o = new Actor[26]
    Int[] tries = new Int[26]
    Int i = 0
    While i < 26
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        a[i].AddItem(Dagger, 1, true)
        Tough(a[i])
        Tough(o[i])
        o[i].SetDontMove(true)
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        al.WatchSwings()
        al.MarkTimes()
        al.DisarmOnSwing(OurDisarm, o[i])
        tries[i] = 1
        Fight(a[i], o[i])
        i += 1
    EndWhile
    Float t0 = Now()
    Float frame = -1.0
    Float poll = -1.0
    ; Every 2 s: a fighter still holding its sword 2 s after a cast is
    ; given another try.
    Float[] castSeen = new Float[26]
    While Now() - t0 < 40.0
        Utility.Wait(2.0)
        If frame < 0.0 && Now() - t0 > 4.0
            frame = FrameTime()
            poll = PollPeriod()
        EndIf
        i = 0
        While i < 26
            VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
            If tries[i] < 3 && a[i].GetEquippedWeapon(false) == IronSword && al.DisarmCast() >= 0.0
                If castSeen[i] <= 0.0
                    castSeen[i] = Now()
                ElseIf Now() - castSeen[i] >= 2.0
                    al.DisarmOnSwing(OurDisarm, o[i])
                    tries[i] = tries[i] + 1
                    castSeen[i] = 0.0
                EndIf
            EndIf
            i += 1
        EndWhile
    EndWhile
    String head = "a swordsman with a dagger, disarmed at a swing, fighting on against a held one; during it a frame " + Num(frame) + " s, this script's Wait(0.05) " + Num(poll) + " s; s from its logger's mark (Dagger #" + Dagger.GetFormID() + "):\n"
    String r = head
    RearmPage2 = "(the rearm test's second page) " + head
    i = 0
    While i < 26
        VrmAt21ActorLog al = a[i] as VrmAt21ActorLog
        String line = "  " + Where(i) + ": " + tries[i] + " tries; " + al.Disarmed()
        If al.DisarmArmed() >= 0.0 && al.DisarmLost() >= 0.0
            line += ": armed " + Num(al.DisarmArmed() - al.DisarmLost()) + " after the loss"
        EndIf
        line += "; holds " + Id(a[i].GetEquippedWeapon(false)) + " at the end\n"
        If i < 13
            r += line
        Else
            RearmPage2 += line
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
    SweepPens(Dagger, 26)
    return r
EndFunction

String Function TestRearmMore()
    return RearmPage2
EndFunction

; isolation: whether a pen keeps its actors from noticing the next pen's,
; in height too. In a 3D checkerboard (FightPen), 14 pens hold a Green
; fighter fighting a level 1 swordsman; 12 an idle Red fighter (Red is
; Green's enemy), fights on four of its sides. Each watcher's combat state
; read every second for 30 s (pens25: 1400 apart, a third searched; 3500
; apart, none did).
String Function TestIsolation()
    Actor[] w = new Actor[26]
    Actor[] g = new Actor[26]
    Actor[] o = new Actor[26]
    Float[] firstAt = new Float[26]
    Int[] firstState = new Int[26]
    Int i = 0
    While i < 26
        firstAt[i] = -1.0
        If FightPen(i)
            g[i] = SpawnPen(GreenFighterBase, i, 0.0, -100.0)
            o[i] = SpawnPen(LowFighterBase, i, 0.0, 100.0)
            Tough(g[i])
            Tough(o[i])
        Else
            w[i] = SpawnPen(RedFighterBase, i, 0.0, 0.0)
            Tough(w[i])
        EndIf
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 26
        If g[i] != None
            Fight(g[i], o[i])
        EndIf
        i += 1
    EndWhile
    Float t0 = Now()
    While Now() - t0 < 30.0
        Utility.Wait(1.0)
        i = 0
        While i < 26
            If w[i] != None && firstAt[i] < 0.0 && w[i].GetCombatState() > 0
                firstAt[i] = Now() - t0
                firstState[i] = w[i].GetCombatState()
            EndIf
            i += 1
        EndWhile
    EndWhile
    String r = "idle Red watchers beside pens where Greens fight; each watcher's first combat state above 0 and when (-1: none in 30 s), its target at the end:\n"
    i = 0
    While i < 26
        If w[i] != None
            Actor t = w[i].GetCombatTarget()
            String whom = "none"
            If t != None
                whom = Id(t) + ", " + Math.Floor(w[i].GetDistance(t)) + " off"
            EndIf
            r += "  " + Where(i) + ": state " + firstState[i] + " at " + Num(firstAt[i]) + "; target " + whom + "\n"
        EndIf
        i += 1
    EndWhile
    i = 0
    While i < 26
        If w[i] != None
            w[i].StopCombat()
            Gone(w[i])
        Else
            g[i].StopCombat()
            o[i].StopCombat()
            Gone(g[i])
            Gone(o[i])
        EndIf
        i += 1
    EndWhile
    SweepPens(IronSword, 26)
    return r
EndFunction
