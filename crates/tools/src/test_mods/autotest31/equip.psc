; autotest31, in the test pens: what a fighter puts in hand (plans/combat-ai.md
; step 0): entering the pens, rearming after a disarm out of combat or
; against a held opponent, switching between bow and blade, and weapons on
; the floor.

String Function TestPensEnter()
    GoPens()
    return "in the booth: interior " + Player.IsInInterior() + ", z above the pens " + Num(Player.GetPositionZ() - Pen4.GetPositionZ()) + "\n"
EndFunction

; A weapon in a few letters.
String Function WeapName(Weapon w)
    If w == None
        return "none"
    ElseIf w == IronSword
        return "sword"
    ElseIf w == Dagger
        return "dagger"
    ElseIf w == HuntingBow
        return "bow"
    EndIf
    return Id(w)
EndFunction

; rearm (known_ambiguities/disarm.md): autotest30's disarmed fighter drew a
; carried dagger 2.75 to 2.79 s after, fighting on, and never once out of
; combat; autotest23's, against a held (SetDontMove) opponent, hadn't after
; 4 s. A level 1 fighter with a sword and a dagger is disarmed mid-swing by
; our Disarm from its opponent, as in autotest30. Pens 0-2: both stop
; fighting at once, 5 s out of combat, then fight again (the opponent
; free); 3-5: the same, the opponent held when they fight again; 6-8: they
; fight on, the opponent held from the start (autotest23's setup). Watched
; 30 s from the fight (again): when it first holds a weapon, and which.
String Function TestRearmAgain()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    Int[] phase = new Int[9]
    Int[] tries = new Int[9]
    Float[] castAt = new Float[9]
    Float[] disarmedAt = new Float[9]
    Float[] fightAt = new Float[9]
    Float[] armedAt = new Float[9]
    String[] armedWith = new String[9]
    String[] whileOut = new String[9]
    Int i = 0
    While i < 9
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -100.0)
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        a[i].AddItem(Dagger, 1, true)
        Tough(a[i])
        Tough(o[i])
        If i >= 6
            o[i].SetDontMove(true)
        EndIf
        armedAt[i] = -1.0
        disarmedAt[i] = -1.0
        whileOut[i] = "nothing"
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 9
        Fight(a[i], o[i])
        i += 1
    EndWhile
    ; phase 0: waiting for a swing; 1: cast, the sword not yet seen to go;
    ; 4: disarmed, out of combat for 5 s; 2: fighting (again), watched 30 s;
    ; 3: done.
    Float t0 = Now()
    Int done = 0
    While done < 9 && Now() - t0 < 150.0
        done = 0
        i = 0
        While i < 9
            Actor n = a[i]
            Float now = Now()
            If phase[i] == 0
                If n.GetAnimationVariableBool("IsAttacking")
                    OurDisarm.Cast(o[i], n)
                    castAt[i] = now
                    tries[i] = tries[i] + 1
                    phase[i] = 1
                EndIf
            ElseIf phase[i] == 1
                If n.GetEquippedWeapon(false) == None
                    disarmedAt[i] = now
                    If i < 6
                        n.StopCombat()
                        o[i].StopCombat()
                        phase[i] = 4
                    Else
                        fightAt[i] = now
                        phase[i] = 2
                    EndIf
                ElseIf now - castAt[i] > 1.5
                    If tries[i] >= 3
                        phase[i] = 3
                    Else
                        phase[i] = 0
                    EndIf
                EndIf
            ElseIf phase[i] == 4
                Weapon w = n.GetEquippedWeapon(false)
                If w != None && whileOut[i] == "nothing"
                    whileOut[i] = WeapName(w) + " at " + Num(now - disarmedAt[i])
                EndIf
                If now - disarmedAt[i] >= 5.0
                    If i >= 3
                        o[i].SetDontMove(true)
                    EndIf
                    Fight(n, o[i])
                    fightAt[i] = now
                    phase[i] = 2
                EndIf
            ElseIf phase[i] == 2
                Weapon w = n.GetEquippedWeapon(false)
                If armedAt[i] < 0.0 && w != None
                    armedAt[i] = now - fightAt[i]
                    armedWith[i] = WeapName(w)
                EndIf
                If now - fightAt[i] >= 30.0
                    phase[i] = 3
                EndIf
            EndIf
            If phase[i] == 3
                done += 1
            EndIf
            i += 1
        EndWhile
        Utility.Wait(0.05)
    EndWhile
    String r = "a level 1 fighter (sword and dagger) disarmed mid-swing; s from the fight (again) to holding a weapon (-1: not in 30 s):\n"
    i = 0
    While i < 9
        String setup = "5 s out of combat, then the opponent free"
        If i >= 6
            setup = "fighting on, the opponent held throughout"
        ElseIf i >= 3
            setup = "5 s out of combat, then the opponent held"
        EndIf
        r += "  pen " + i + " (" + setup + "): " + tries[i] + " casts, "
        If disarmedAt[i] < 0.0
            r += "never disarmed\n"
        Else
            Actor n = a[i]
            r += "armed after " + Num(armedAt[i]) + " with " + armedWith[i]
            If i < 6
                r += "; while out of combat " + whileOut[i]
            EndIf
            r += "; at the end " + WeapName(n.GetEquippedWeapon(false)) + ", state " + n.GetCombatState() + ", drawn " + n.IsWeaponDrawn() + "\n"
        EndIf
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
    SweepPens(Dagger)
    return r
EndFunction

; bow and blade: an archer (csHumanMissile, a hunting bow, 60 iron arrows)
; carrying a sword too, against a level 1 swordsman. Pens 0-2: from
; opposite corners (about 850 apart), the opponent closing; 3-5: 100 apart,
; and after 20 s the opponent moved to the far corner and held; 6-8: 100
; apart, no sword carried (what an archer does in reach). What it holds,
; read every 0.1 s for 40 s: each change with the time and the distance
; to the opponent (at most 8 a pen), and the arrows it shot.
String Function TestBowBlade()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    String[] changes = new String[9]
    String[] held = new String[9]
    Int[] count = new Int[9]
    Int[] arrows = new Int[9]
    Int i = 0
    While i < 9
        If i < 3
            a[i] = SpawnPen(ArcherBladeBase, i, -300.0, -300.0)
            o[i] = SpawnPen(LowFighterBase, i, 300.0, 300.0)
        ElseIf i < 6
            a[i] = SpawnPen(ArcherBladeBase, i, 0.0, -50.0)
            o[i] = SpawnPen(LowFighterBase, i, 0.0, 50.0)
        Else
            a[i] = SpawnPen(ArcherOnlyBase, i, 0.0, -50.0)
            o[i] = SpawnPen(LowFighterBase, i, 0.0, 50.0)
        EndIf
        Tough(a[i])
        Tough(o[i])
        held[i] = "-"
        i += 1
    EndWhile
    Utility.Wait(2.0)
    i = 0
    While i < 9
        arrows[i] = a[i].GetItemCount(IronArrow)
        changes[i] = "at the start " + WeapName(a[i].GetEquippedWeapon(false)) + " d " + Math.Floor(a[i].GetDistance(o[i])) + ";"
        Fight(a[i], o[i])
        i += 1
    EndWhile
    Float t0 = Now()
    Bool moved = false
    While Now() - t0 < 40.0
        Float t = Now() - t0
        If !moved && t >= 20.0
            i = 3
            While i < 6
                o[i].MoveTo(Pen(i), 380.0, 380.0, 0.0, false)
                o[i].SetDontMove(true)
                changes[i] = changes[i] + " moved@" + Num(t) + ";"
                i += 1
            EndWhile
            moved = true
        EndIf
        i = 0
        While i < 9
            Actor n = a[i]
            String now = WeapName(n.GetEquippedWeapon(false))
            If !n.IsWeaponDrawn()
                now += " sheathed"
            EndIf
            If now != held[i]
                held[i] = now
                count[i] = count[i] + 1
                If count[i] <= 8
                    changes[i] = changes[i] + " " + now + "@" + Num(t) + " d " + Math.Floor(n.GetDistance(o[i]))
                EndIf
            EndIf
            i += 1
        EndWhile
        Utility.Wait(0.1)
    EndWhile
    String r = "an archer (csHumanMissile) against a swordsman; what it held, @s from the fight, d its distance (40 s):\n"
    i = 0
    While i < 9
        String setup = "sword too, from 850"
        If i >= 6
            setup = "bow only, from 100"
        ElseIf i >= 3
            setup = "sword too, from 100, then the opponent far"
        EndIf
        r += "  pen " + i + " (" + setup + "): " + changes[i] + "; " + count[i] + " changes, " + (arrows[i] - a[i].GetItemCount(IronArrow)) + " arrows shot\n"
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
    SweepPens(IronArrow)
    return r
EndFunction

; floor weapons (autotest30: with nothing carried, a disarmed fighter
; picked its sword up 11 to 27 s after): a level 1 fighter with its sword
; taken away fights another, with weapons lying in the pen. Pens 0-2: a
; sword 100 off and a dagger 500 off; 3-5: the dagger 100 off and the
; sword 500 off; 6-8: a dagger carried and in hand, a sword 300 off.
; Watched 60 s: each change in hand with the time, and what still lies
; in the pen at the end.
String Function TestFloorWeapons()
    Actor[] a = new Actor[9]
    Actor[] o = new Actor[9]
    String[] changes = new String[9]
    String[] held = new String[9]
    Int i = 0
    While i < 9
        a[i] = SpawnPen(LowFighterLoggedBase, i, 0.0, -150.0)
        o[i] = SpawnPen(LowFighterBase, i, 0.0, 150.0)
        Tough(a[i])
        Tough(o[i])
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 9
        Actor n = a[i]
        n.RemoveItem(IronSword, 1, true)
        If i < 3
            PutPen(IronSword, i, 100.0, -150.0, 10.0)
            PutPen(Dagger, i, -300.0, 250.0, 10.0)
        ElseIf i < 6
            PutPen(Dagger, i, 100.0, -150.0, 10.0)
            PutPen(IronSword, i, -300.0, 250.0, 10.0)
        Else
            n.AddItem(Dagger, 1, true)
            n.EquipItem(Dagger, false, true)
            PutPen(IronSword, i, 300.0, -150.0, 10.0)
        EndIf
        i += 1
    EndWhile
    Utility.Wait(1.5)
    i = 0
    While i < 9
        held[i] = WeapName(a[i].GetEquippedWeapon(false))
        changes[i] = "at the start " + held[i] + ";"
        Fight(a[i], o[i])
        i += 1
    EndWhile
    Float t0 = Now()
    While Now() - t0 < 60.0
        Float t = Now() - t0
        i = 0
        While i < 9
            String now = WeapName(a[i].GetEquippedWeapon(false))
            If now != held[i]
                held[i] = now
                changes[i] = changes[i] + " " + now + "@" + Num(t)
            EndIf
            i += 1
        EndWhile
        Utility.Wait(0.1)
    EndWhile
    String r = "a level 1 fighter, its sword taken, fighting with weapons on the floor; in hand @s from the fight (60 s):\n"
    i = 0
    While i < 9
        String setup = "sword 100, dagger 500"
        If i >= 6
            setup = "dagger in hand, sword 300"
        ElseIf i >= 3
            setup = "dagger 100, sword 500"
        EndIf
        Actor n = a[i]
        Bool swordLies = Game.FindClosestReferenceOfTypeFromRef(IronSword, Pen(i), 700.0) != None
        Bool daggerLies = Game.FindClosestReferenceOfTypeFromRef(Dagger, Pen(i), 700.0) != None
        r += "  pen " + i + " (" + setup + "): " + changes[i] + "; carries sword " + n.GetItemCount(IronSword) + ", dagger " + n.GetItemCount(Dagger) + "; lying: sword " + swordLies + ", dagger " + daggerLies + "\n"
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
    SweepPens(Dagger)
    return r
EndFunction
