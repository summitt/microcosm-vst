// ==== FUN_11a02f48 @ 11a02f48 ====

/* WARNING: Removing unreachable block (ram,0x11a03aa4) */
/* WARNING: Removing unreachable block (ram,0x11a03aee) */
/* WARNING: Removing unreachable block (ram,0x11a03ada) */
/* WARNING: Removing unreachable block (ram,0x11a03b20) */
/* WARNING: Removing unreachable block (ram,0x11a03b5e) */
/* WARNING: Removing unreachable block (ram,0x11a039b2) */
/* WARNING: Removing unreachable block (ram,0x11a03916) */
/* WARNING: Removing unreachable block (ram,0x11a038be) */
/* WARNING: Removing unreachable block (ram,0x11a038b6) */
/* WARNING: Removing unreachable block (ram,0x11a038ae) */
/* WARNING: Removing unreachable block (ram,0x11a03890) */
/* WARNING: Removing unreachable block (ram,0x11a03414) */
/* WARNING: Removing unreachable block (ram,0x11a03406) */
/* WARNING: Removing unreachable block (ram,0x11a033f8) */
/* WARNING: Removing unreachable block (ram,0x11a033d2) */
/* WARNING: Removing unreachable block (ram,0x11a032a6) */
/* WARNING: Removing unreachable block (ram,0x11a0326e) */
/* WARNING: Removing unreachable block (ram,0x11a0325e) */
/* WARNING: Removing unreachable block (ram,0x11a0324c) */
/* WARNING: Removing unreachable block (ram,0x11a03236) */
/* WARNING: Removing unreachable block (ram,0x11a0325c) */
/* WARNING: Removing unreachable block (ram,0x11a03294) */
/* WARNING: Removing unreachable block (ram,0x11a03302) */
/* WARNING: Removing unreachable block (ram,0x11a033f2) */
/* WARNING: Removing unreachable block (ram,0x11a03404) */
/* WARNING: Removing unreachable block (ram,0x11a03412) */
/* WARNING: Removing unreachable block (ram,0x11a03424) */
/* WARNING: Removing unreachable block (ram,0x11a038a6) */
/* WARNING: Removing unreachable block (ram,0x11a038b4) */
/* WARNING: Removing unreachable block (ram,0x11a038b8) */
/* WARNING: Removing unreachable block (ram,0x11a038f4) */
/* WARNING: Removing unreachable block (ram,0x11a03928) */
/* WARNING: Removing unreachable block (ram,0x11a03b5a) */
/* WARNING: Removing unreachable block (ram,0x11a03b2e) */
/* WARNING: Removing unreachable block (ram,0x11a03b32) */
/* WARNING: Removing unreachable block (ram,0x11a03aea) */
/* WARNING: Removing unreachable block (ram,0x11a03a94) */
/* WARNING: Removing unreachable block (ram,0x11a03aa8) */
/* WARNING: Removing unreachable block (ram,0x11a03b4c) */
/* WARNING: Globals starting with '_' overlap smaller symbols at the same address */
/* WARNING: Restarted to delay deadcode elimination for space: ram */

void FUN_11a02f48(uint param_1)

{
  int *piVar1;
  uint *puVar2;
  ulonglong uVar3;
  longlong lVar4;
  char cVar5;
  char cVar6;
  byte bVar7;
  uint uVar8;
  uint uVar9;
  int iVar10;
  int iVar11;
  int iVar12;
  int extraout_R1;
  int extraout_R1_00;
  int iVar13;
  int iVar14;
  undefined4 uVar15;
  int iVar16;
  int iVar17;
  undefined4 *puVar18;
  undefined4 *puVar19;
  int *piVar20;
  int *piVar21;
  undefined4 *puVar22;
  int *piVar23;
  int *piVar24;
  int *piVar25;
  int *p0;
  int *piVar26;
  int *p1;
  undefined1 *puVar27;
  uint in_B0;
  uint in_B1;
  uint uVar28;
  int iVar29;
  int iVar30;
  int iVar31;
  bool bVar32;
  undefined4 *puStack_1c;
  
  uVar28 = 0;
  uVar9 = 0;
  cVar5 = *(char *)(param_1 + 0x91);
  cVar6 = *(char *)(param_1 + 0x90);
  if (cVar5 != cVar6) {
    if ((cVar6 == '\x01') && (cVar5 == '\0')) {
      iVar12 = FUN_11a01b46(param_1 + 0x94,0,0x3a83126f);
      bVar32 = iVar12 <= DAT_11902b88;
      *(int *)(param_1 + 0x94) = iVar12;
      if (bVar32) {
        *(undefined4 *)(param_1 + 0x94) = 0;
        *(undefined1 *)(param_1 + 0x91) = *(undefined1 *)(param_1 + 0x90);
        FUN_11a04f6e(1);
      }
    }
    else if ((cVar6 == '\0') && (cVar5 == '\x01')) {
      iVar12 = FUN_11a01b46(param_1 + 0x94,0x7fffffff,0x3a83126f);
      *(int *)(param_1 + 0x94) = iVar12;
      if (0x7ffffffd < iVar12) {
        *(undefined1 *)(param_1 + 0x91) = *(undefined1 *)(param_1 + 0x90);
        FUN_11a04f6e(0);
      }
    }
  }
  bVar7 = DAT_11b0060c;
  bVar32 = DAT_11b0060c != 0;
  *(undefined1 *)(param_1 + 0xfe2) = *(undefined1 *)(param_1 + 0xfe3);
  puVar22 = &DAT_11902cc0;
  if (bVar32) {
    iVar12 = 0;
    puVar18 = &DAT_11902cc0;
    do {
      iVar29 = 0;
      puVar19 = puVar18;
      do {
        puVar18 = puVar19 + 1;
        FUN_11a016e4(*puVar19,iVar12 + 1);
        bVar7 = DAT_11b0060c;
        if ((int)(uint)DAT_11b0060c <= extraout_R1) goto LAB_11a02fc4;
        iVar12 = extraout_R1;
      } while ((iVar29 != 0) && (iVar29 = iVar29 + -1, puVar19 = puVar18, iVar29 != 0));
    } while( true );
  }
LAB_11a02fc4:
  if (bVar7 != 0) {
    iVar12 = 0;
    do {
      iVar29 = 0;
      puVar18 = puVar22;
      do {
        puVar22 = puVar18 + 1;
        FUN_11a01714(*puVar18,iVar12 + 1);
        if ((int)(uint)DAT_11b0060c <= extraout_R1_00) goto LAB_11a02fe0;
        iVar12 = extraout_R1_00;
      } while ((iVar29 != 0) && (iVar29 = iVar29 + -1, puVar18 = puVar22, iVar29 != 0));
    } while( true );
  }
LAB_11a02fe0:
  if (*(char *)(param_1 + 0x10ec) == '\x01') {
    iVar12 = *(int *)(param_1 + 0x10f0);
    uVar8 = iVar12 + 0x4b0;
    if ((int)uVar8 < 0) {
      uVar8 = iVar12 + 0x52660b0;
    }
    else if (86399999 < (int)uVar8) {
      uVar8 = iVar12 + 0xfad9a8b0;
    }
    if (uVar8 < *(uint *)(param_1 + 0x234)) {
      FUN_11a01c2e(param_1);
    }
  }
  if (*(char *)(param_1 + 0x10ed) == '\x01') {
    FUN_11a01c4a(param_1);
  }
  FUN_11a027f0(param_1);
  p0 = (int *)(param_1 + 0xa0c);
  p1 = (int *)(param_1 + 0x9cc);
  iVar29 = *(int *)(param_1 + 0xd0);
  piVar21 = &DAT_11800590 + (uint)DAT_11902b80 * 0x20;
  iVar12 = -iVar29;
  iVar30 = 0x10;
  piVar20 = p1;
  piVar24 = p0;
  do {
    piVar26 = piVar21 + 1;
    iVar10 = -*piVar21;
    *piVar24 = iVar10;
    piVar24 = piVar24 + 1;
    piVar21 = piVar21 + 2;
    iVar17 = -*piVar26;
    iVar17 = (uint)(iVar17 < iVar29) * iVar17 + (uint)(iVar29 <= iVar17) * iVar29;
    *piVar20 = (uint)(iVar17 < iVar12) * iVar12 + (uint)(iVar12 <= iVar17) * iVar17;
    if (iVar29 < iVar10) {
      piVar20[0x10] = iVar29;
      iVar10 = iVar29;
    }
    if (iVar10 < iVar12) {
      piVar20[0x10] = iVar12;
    }
  } while ((iVar30 != 0) && (iVar30 = iVar30 + -1, piVar20 = piVar20 + 1, iVar30 != 0));
  rom_vec_0401730c(p1,p1,0x10,&DAT_11902dc8);
  rom_vec_0401730c(p0,p0,0x10,&DAT_11902e68);
  iVar12 = 0x10;
  if (*(int *)(param_1 + 0x50) == 0) {
    memcpy(p0,p1,0x40);
  }
  else if (*(int *)(param_1 + 0x50) == 3) {
    memset(p0,0,0x40);
  }
  piVar20 = (int *)(param_1 + 0xf54);
  memcpy(piVar20,p1,0x40);
  memcpy((void *)(param_1 + 0xf94),p0,0x40);
  if (*(char *)(param_1 + 0x91) != '\0') {
    **(undefined4 **)(param_1 + 0xfd4) = 0;
    *(undefined4 *)(*(int *)(param_1 + 0xfd4) + 0x40) = 0;
    iVar12 = 0;
    **(undefined4 **)(param_1 + 0xfd8) = 0;
    *(undefined4 *)(*(int *)(param_1 + 0xfd8) + 0x40) = 0;
    *(undefined4 *)(param_1 + 0xbcc) = 0;
    *(undefined4 *)(param_1 + 0xc0c) = 0;
    **(undefined4 **)(param_1 + 0xfdc) = 0;
    *(undefined4 *)(*(int *)(param_1 + 0xfdc) + 0x40) = 0;
    uVar9 = *(int *)(param_1 + 0x234) + 1;
    *(undefined4 *)(param_1 + 0x106c) = 0;
    if (86400000 < uVar9) {
      uVar9 = 0;
    }
    *(undefined4 *)(param_1 + 0x10ac) = 0;
    *(uint *)(param_1 + 0x234) = uVar9;
    iVar29 = 0xf;
    puVar22 = (undefined4 *)(param_1 + 0xbd0);
    puStack_1c = (undefined4 *)(param_1 + 0x1070);
    do {
      piVar20 = p1;
      iVar30 = *(int *)(param_1 + 0xfd4);
      *piVar20 = 0;
      iVar12 = iVar12 + 4;
      piVar20[0x10] = 0;
      *(undefined4 *)(iVar30 + iVar12) = 0;
      *(undefined4 *)(*(int *)(param_1 + 0xfd4) + 0x40 + iVar12) = 0;
      *(undefined4 *)(*(int *)(param_1 + 0xfd8) + iVar12) = 0;
      *(undefined4 *)(*(int *)(param_1 + 0xfd8) + 0x40 + iVar12) = 0;
      iVar30 = *(int *)(param_1 + 0xfdc);
      *puVar22 = 0;
      puVar22[0x10] = 0;
      *(undefined4 *)(iVar30 + iVar12) = 0;
      *(undefined4 *)(*(int *)(param_1 + 0xfdc) + 0x40 + iVar12) = 0;
      uVar9 = *(int *)(param_1 + 0x234) + 1;
      if (86400000 < uVar9) {
        uVar9 = 0;
      }
      *(uint *)(param_1 + 0x234) = uVar9;
      *puStack_1c = 0;
      puStack_1c[0x10] = 0;
    } while ((iVar29 != 0) &&
            (iVar29 = iVar29 + -1, puVar22 = puVar22 + 1, p1 = piVar20 + 1,
            puStack_1c = puStack_1c + 1, iVar29 != 0));
    piVar20[1] = 0;
    piVar20[0x11] = 0;
    return;
  }
  if (*(char *)(param_1 + 0xfe0) == '\0') {
    FUN_11a06d34(param_1 + 0x164c,p1,param_1 + 0xa4c);
  }
  else {
    (**(code **)(*DAT_11902b4c + 8))(DAT_11902b4c,piVar20);
    piVar21 = DAT_11902b4c + 0x20;
    piVar24 = (int *)(param_1 + 0x9cc);
    if (uVar9 != 0) {
      uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x9cc;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar24 = (int *)(in_B0 + (int)uVar3);
    }
    iVar29 = 0x10;
    do {
      piVar26 = piVar21 + 0x10;
      if (uVar28 != 0) {
        uVar3 = (ZEXT48(piVar21) - (ulonglong)in_B1) + 0x40;
        if (uVar28 <= uVar3) {
          uVar3 = uVar3 - uVar28;
        }
        piVar26 = (int *)(in_B1 + (int)uVar3);
      }
      iVar30 = *piVar21;
      piVar21 = piVar24 + 0x20;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(piVar24) - (ulonglong)in_B0) + 0x80;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        piVar21 = (int *)(in_B0 + (int)uVar3);
      }
      iVar10 = *piVar24;
      *piVar21 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
                 ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
      piVar24 = piVar21 + -0x10;
      if (uVar9 != 0) {
        lVar4 = (ZEXT48(piVar21) - (ulonglong)in_B0) + -0x40;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar9;
        }
        piVar24 = (int *)(in_B0 + (int)lVar4);
      }
      piVar21 = piVar26 + -0xf;
      if (uVar28 != 0) {
        lVar4 = (ZEXT48(piVar26) - (ulonglong)in_B1) + -0x3c;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar28;
        }
        piVar21 = (int *)(in_B1 + (int)lVar4);
      }
      iVar30 = *piVar26;
      piVar26 = piVar24 + 0x20;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(piVar24) - (ulonglong)in_B0) + 0x80;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        piVar26 = (int *)(in_B0 + (int)uVar3);
      }
      iVar10 = *piVar24;
      *piVar26 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
                 ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
      piVar24 = piVar26 + -0x2f;
      if (uVar9 != 0) {
        lVar4 = (ZEXT48(piVar26) - (ulonglong)in_B0) + -0xbc;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar9;
        }
        piVar24 = (int *)(in_B0 + (int)lVar4);
      }
    } while ((iVar29 != 0) && (iVar29 = iVar29 + -1, iVar29 != 0));
    FUN_11a06d34(param_1 + 0x164c,param_1 + 0xa4c);
  }
  piVar24 = (int *)(param_1 + 0xa8c);
  if (uVar9 != 0) {
    uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0xa8c;
    if (uVar9 <= uVar3) {
      uVar3 = uVar3 - uVar9;
    }
    piVar24 = (int *)(in_B0 + (int)uVar3);
  }
  iVar29 = *(int *)(param_1 + 0xa4c);
  iVar29 = (uint)(iVar29 < 0) * -iVar29 + (uint)(-1 < iVar29) * iVar29;
  iVar29 = iVar29 - (uint)(iVar29 == -0x80000000);
  piVar21 = piVar24 + 1;
  if (uVar9 != 0) {
    uVar3 = (ZEXT48(piVar24) - (ulonglong)in_B0) + 4;
    if (uVar9 <= uVar3) {
      uVar3 = uVar3 - uVar9;
    }
    piVar21 = (int *)(in_B0 + (int)uVar3);
  }
  iVar30 = *piVar24;
  iVar17 = (uint)(iVar30 < 0) * -iVar30 + (uint)(-1 < iVar30) * iVar30;
  iVar17 = iVar17 - (uint)(iVar17 == -0x80000000);
  *(undefined4 *)(param_1 + 0x75c) = 0;
  iVar11 = iVar29 >> 1;
  iVar30 = *(int *)(param_1 + 0x710);
  iVar13 = iVar17 >> 1;
  iVar10 = *(int *)(param_1 + 0x740);
  iVar31 = 0xf;
  piVar24 = (int *)(param_1 + 0xb4c);
  piVar26 = (int *)(param_1 + 0xacc);
  do {
    piVar25 = piVar26;
    piVar23 = piVar24;
    iVar11 = (iVar11 + iVar13) * (uint)!SCARRY4(iVar11,iVar13) +
             ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar13);
    *piVar25 = iVar29;
    piVar24 = (int *)(param_1 + 0x714);
    if (iVar30 >= iVar11) {
      piVar24 = (int *)(param_1 + 0x718);
    }
    piVar25[0x10] = iVar17;
    *(bool *)(param_1 + 0x720) = iVar30 < iVar11;
    piVar1 = piVar21 + 1;
    if (uVar9 != 0) {
      uVar3 = (ZEXT48(piVar21) - (ulonglong)in_B0) + 4;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar1 = (int *)(in_B0 + (int)uVar3);
    }
    iVar29 = *piVar21;
    iVar17 = (uint)(iVar29 < 0) * -iVar29 + (uint)(-1 < iVar29) * iVar29;
    iVar17 = iVar17 - (uint)(iVar17 == -0x80000000);
    iVar29 = (int)((longlong)
                   (int)((iVar30 - iVar11) * (uint)!SBORROW4(iVar30,iVar11) +
                        ((iVar30 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar30,iVar11)) *
                   (longlong)*piVar24 >> 0x1f);
    iVar30 = (iVar11 + iVar29) * (uint)!SCARRY4(iVar11,iVar29) +
             ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar29);
    piVar24 = (int *)(param_1 + 0x744);
    if (iVar10 >= iVar30) {
      piVar24 = (int *)(param_1 + 0x748);
    }
    *(bool *)(param_1 + 0x750) = iVar10 < iVar30;
    iVar29 = piVar25[-0x1f];
    iVar29 = (uint)(iVar29 < 0) * -iVar29 + (uint)(-1 < iVar29) * iVar29;
    iVar29 = iVar29 - (uint)(iVar29 == -0x80000000);
    iVar10 = (int)((longlong)
                   (int)((iVar10 - iVar30) * (uint)!SBORROW4(iVar10,iVar30) +
                        ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar30)) *
                   (longlong)*piVar24 >> 0x1f);
    iVar10 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
             ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
    iVar11 = iVar29 >> 1;
    *piVar23 = iVar10;
    iVar13 = iVar17 >> 1;
  } while ((iVar31 != 0) &&
          (iVar31 = iVar31 + -1, piVar24 = piVar23 + 1, piVar26 = piVar25 + 1, piVar21 = piVar1,
          iVar31 != 0));
  iVar11 = (iVar11 + iVar13) * (uint)!SCARRY4(iVar11,iVar13) +
           ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar13);
  piVar25[1] = iVar29;
  piVar24 = (int *)(param_1 + 0x714);
  if (iVar30 >= iVar11) {
    piVar24 = (int *)(param_1 + 0x718);
  }
  piVar25[0x11] = iVar17;
  *(bool *)(param_1 + 0x720) = iVar30 < iVar11;
  iVar29 = (int)((longlong)
                 (int)((iVar30 - iVar11) * (uint)!SBORROW4(iVar30,iVar11) +
                      ((iVar30 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar30,iVar11)) *
                 (longlong)*piVar24 >> 0x1f);
  iVar29 = (iVar11 + iVar29) * (uint)!SCARRY4(iVar11,iVar29) +
           ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar29);
  piVar24 = (int *)(param_1 + 0x744);
  if (iVar10 >= iVar29) {
    piVar24 = (int *)(param_1 + 0x748);
  }
  *(bool *)(piVar25 + -0xed) = iVar10 < iVar29;
  iVar30 = (int)((longlong)
                 (int)((iVar10 - iVar29) * (uint)!SBORROW4(iVar10,iVar29) +
                      ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar29)) *
                 (longlong)*piVar24 >> 0x1f);
  iVar30 = (iVar29 + iVar30) * (uint)!SCARRY4(iVar29,iVar30) +
           ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar30);
  piVar23[1] = iVar30;
  piVar23[-0x11a] = iVar29;
  piVar23[-0x10a] = iVar29;
  piVar23[-0x11d] = iVar29;
  piVar23[-0x10e] = iVar30;
  piVar23[-0x111] = iVar30;
  iVar29 = rom_vec_0401acfc((int *)(param_1 + 0xb4c),0x10);
  piVar23[-0x10b] = iVar29;
  if ((char)piVar23[0x117] != '\0') {
    piVar21 = DAT_11902b4c + 0x20;
    piVar24 = (int *)(param_1 + 0x114c);
    if (uVar9 != 0) {
      uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x114c;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar24 = (int *)(in_B0 + (int)uVar3);
    }
    iVar29 = 0x10;
    do {
      *piVar21 = (int)((longlong)*piVar21 * (longlong)*piVar24 >> 0x1f);
      piVar26 = piVar21 + 0x10;
      if (uVar28 != 0) {
        uVar3 = (ZEXT48(piVar21) - (ulonglong)in_B1) + 0x40;
        if (uVar28 <= uVar3) {
          uVar3 = uVar3 - uVar28;
        }
        piVar26 = (int *)(in_B1 + (int)uVar3);
      }
      piVar21 = piVar24 + -0x7e;
      if (uVar9 != 0) {
        lVar4 = (ZEXT48(piVar24) - (ulonglong)in_B0) + -0x1f8;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar9;
        }
        piVar21 = (int *)(in_B0 + (int)lVar4);
      }
      *piVar26 = (int)((longlong)*piVar26 * (longlong)*piVar24 >> 0x1f);
      piVar24 = piVar26 + -0x10;
      if (uVar28 != 0) {
        lVar4 = (ZEXT48(piVar26) - (ulonglong)in_B1) + -0x40;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar28;
        }
        piVar24 = (int *)(in_B1 + (int)lVar4);
      }
      piVar26 = piVar24 + 0x10;
      if (uVar28 != 0) {
        uVar3 = (ZEXT48(piVar24) - (ulonglong)in_B1) + 0x40;
        if (uVar28 <= uVar3) {
          uVar3 = uVar3 - uVar28;
        }
        piVar26 = (int *)(in_B1 + (int)uVar3);
      }
      iVar30 = *piVar24;
      iVar10 = *piVar21;
      *piVar21 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
                 ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
      piVar23 = piVar21 + 0x10;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(piVar21) - (ulonglong)in_B0) + 0x40;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        piVar23 = (int *)(in_B0 + (int)uVar3);
      }
      iVar30 = *piVar23;
      piVar21 = piVar26 + -0xf;
      if (uVar28 != 0) {
        lVar4 = (ZEXT48(piVar26) - (ulonglong)in_B1) + -0x3c;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar28;
        }
        piVar21 = (int *)(in_B1 + (int)lVar4);
      }
      iVar10 = *piVar26;
      *piVar23 = (iVar10 + iVar30) * (uint)!SCARRY4(iVar10,iVar30) +
                 ((iVar10 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar10,iVar30);
      piVar24 = piVar23 + 0x6f;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(piVar23) - (ulonglong)in_B0) + 0x1bc;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        piVar24 = (int *)(in_B0 + (int)uVar3);
      }
    } while ((iVar29 != 0) && (iVar29 = iVar29 + -1, iVar29 != 0));
  }
  iVar29 = param_1 + 0xe4c;
  uVar15 = (undefined4)
           ((longlong)
            (int)((longlong)*(int *)(param_1 + 0x124) * (longlong)*(int *)(param_1 + 0x17c) >> 0x1f)
            * (longlong)*(int *)(param_1 + 0xc4) >> 0x1f);
  rom_vec_0401eb70(piVar20,uVar15,iVar29,0x10);
  rom_vec_0401eb70((void *)(param_1 + 0xf94),uVar15,param_1 + 0xe8c,0x10);
  FUN_11a06d34(param_1 + 0x1700,iVar29,iVar29);
  (**(code **)(*DAT_11902d38 + 8))(DAT_11902d38,iVar29);
  if ((*(char *)(param_1 + 0xfe6) != '\x01') || (*(char *)(param_1 + 0xfe4) != '\x01')) {
    piVar20 = DAT_11902d38 + 0x20;
  }
  *(int **)(param_1 + 0xfd4) = piVar20;
  rom_vec_0401eb70(*(undefined4 *)(param_1 + 0x170),piVar20,0x10);
  rom_vec_0401eb70(*(undefined4 *)(param_1 + 0x170),*(int *)(param_1 + 0xfd4) + 0x40,0x10);
  iVar29 = 0;
  do {
    puVar22 = (undefined4 *)(*(int *)(param_1 + 0xfd4) + iVar29);
    FUN_11a08298(param_1 + 0x238,*puVar22,puVar22[0x10],*(int *)(param_1 + 0x1118) + 0x140000);
    iVar12 = iVar12 + -1;
    *(undefined4 *)(*(int *)(param_1 + 0xfd4) + iVar29) = *(undefined4 *)(param_1 + 0x424);
    *(undefined4 *)(*(int *)(param_1 + 0xfd4) + 0x40 + iVar29) = *(undefined4 *)(param_1 + 0x428);
    iVar29 = iVar29 + 4;
  } while (iVar12 != 0);
  if (*(char *)(param_1 + 0xfe6) == '\0') {
    FUN_11a06d34(param_1 + 0x173c,*(undefined4 *)(param_1 + 0xfd4),param_1 + 0xecc);
    *(uint *)(param_1 + 0xfd4) = param_1 + 0xecc;
  }
  piVar20 = (int *)(param_1 + 0xbcc);
  FUN_11a02c94(param_1,*(undefined4 *)(param_1 + 0x1600),*(undefined4 *)(param_1 + 0x1608),
               *(undefined4 *)(param_1 + 0x1bf4),*(undefined4 *)(param_1 + 0xfd4),piVar20,
               param_1 + 0xd4c,*(undefined4 *)(param_1 + 0x1118),param_1 + 0x154c,param_1 + 0x1588,
               param_1 + 0x1780,param_1 + 0x189c,param_1 + 0x19b8,param_1 + 0x1ad4);
  uVar15 = *(undefined4 *)(param_1 + 0x1bf8);
  *(undefined4 *)(param_1 + 0xfd8) = *(undefined4 *)(param_1 + 0xfd4);
  rom_vec_0401eb70(uVar15,*(undefined4 *)(param_1 + 0xfd4),0x10);
  rom_vec_0401eb70(uVar15,*(int *)(param_1 + 0xfd8) + 0x40,0x10);
  iVar30 = 0;
  iVar29 = **(int **)(param_1 + 0xfd8);
  iVar12 = *piVar20;
  **(int **)(param_1 + 0xfd8) =
       (iVar29 + iVar12) * (uint)!SCARRY4(iVar29,iVar12) +
       ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar12);
  iVar12 = *(int *)(param_1 + 0xc0c);
  iVar29 = *(int *)(*(int *)(param_1 + 0xfd8) + 0x40);
  *(uint *)(*(int *)(param_1 + 0xfd8) + 0x40) =
       (iVar29 + iVar12) * (uint)!SCARRY4(iVar29,iVar12) +
       ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar12);
  iVar12 = 0xf;
  do {
    iVar30 = iVar30 + 4;
    iVar29 = piVar20[1];
    piVar24 = (int *)(*(int *)(param_1 + 0xfd8) + iVar30);
    iVar10 = *piVar24;
    *piVar24 = (iVar10 + iVar29) * (uint)!SCARRY4(iVar10,iVar29) +
               ((iVar10 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar10,iVar29);
    iVar29 = piVar20[0x11];
    piVar24 = (int *)(*(int *)(param_1 + 0xfd8) + 0x40 + iVar30);
    iVar10 = *piVar24;
    *piVar24 = (iVar10 + iVar29) * (uint)!SCARRY4(iVar10,iVar29) +
               ((iVar10 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar10,iVar29);
    if (iVar12 == 0) break;
    iVar12 = iVar12 + -1;
    piVar20 = piVar20 + 1;
  } while (iVar12 != 0);
  piVar20 = *(int **)(param_1 + 0xfd8);
  *(undefined4 *)(param_1 + 0x11bc) = *(undefined4 *)(param_1 + 0x11b8);
  if (*(char *)(param_1 + 0x122d) == '\0') {
    iVar12 = 0x10;
    piVar24 = piVar20 + 0x10;
    do {
      iVar30 = *(int *)(param_1 + 0x124c);
      iVar29 = *(int *)(param_1 + 0x1244);
      if (iVar30 != iVar29) {
        if (iVar29 < iVar30) {
          iVar10 = *(int *)(param_1 + 0x11bc);
          iVar29 = (iVar29 + iVar10) * (uint)!SCARRY4(iVar29,iVar10) +
                   ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar10);
          iVar29 = (uint)(iVar29 < iVar30) * iVar29 + (uint)(iVar30 <= iVar29) * iVar30;
          *(int *)(param_1 + 0x1244) = iVar29;
        }
        if (iVar30 < iVar29) {
          iVar30 = *(int *)(param_1 + 0x11bc);
          iVar29 = (iVar29 - iVar30) * (uint)!SBORROW4(iVar29,iVar30) +
                   ((iVar29 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar29,iVar30);
          iVar30 = *(int *)(param_1 + 0x124c);
          iVar29 = (uint)(iVar30 < iVar29) * iVar29 + (uint)(iVar29 <= iVar30) * iVar30;
          *(int *)(param_1 + 0x1244) = iVar29;
        }
      }
      iVar13 = *(int *)(param_1 + 0x11e8);
      iVar31 = *(int *)(param_1 + 0x11ec);
      iVar30 = (iVar13 - iVar31) * (uint)!SBORROW4(iVar13,iVar31) +
               ((iVar13 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar13,iVar31);
      iVar10 = *piVar20;
      iVar10 = (iVar10 - iVar13) * (uint)!SBORROW4(iVar10,iVar13) +
               ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar13);
      iVar17 = (int)((longlong)iVar30 * (longlong)*(int *)(param_1 + 0x11cc) >> 0x1f);
      iVar11 = *(int *)(param_1 + 0x11f0);
      iVar30 = (int)((longlong)iVar30 * (longlong)*(int *)(param_1 + 0x11d0) >> 0x1f);
      _DAT_11902db0 =
           (iVar17 + iVar30) * (uint)!SCARRY4(iVar17,iVar30) +
           ((iVar17 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar17,iVar30);
      iVar14 = *(int *)(param_1 + 0x11f4);
      iVar30 = (int)((longlong)
                     (int)((_DAT_11902db0 + iVar10) * (uint)!SCARRY4(_DAT_11902db0,iVar10) +
                          ((_DAT_11902db0 < 0) + 0x7fffffff) * (uint)SCARRY4(_DAT_11902db0,iVar10))
                     * (longlong)iVar29 >> 0x1f);
      iVar30 = (iVar13 + iVar30) * (uint)!SCARRY4(iVar13,iVar30) +
               ((iVar13 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar13,iVar30);
      *(int *)(param_1 + 0x11e8) = iVar30;
      iVar30 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar30 - iVar31) * (uint)!SBORROW4(iVar30,iVar31) +
                          ((iVar30 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar30,iVar31)) >> 0x1f);
      iVar30 = (iVar31 + iVar30) * (uint)!SCARRY4(iVar31,iVar30) +
               ((iVar31 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar31,iVar30);
      iVar16 = *(int *)(param_1 + 0x1200);
      iVar10 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar30 - iVar11) * (uint)!SBORROW4(iVar30,iVar11) +
                          ((iVar30 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar30,iVar11)) >> 0x1f);
      iVar10 = (iVar11 + iVar10) * (uint)!SCARRY4(iVar11,iVar10) +
               ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar10);
      *(int *)(param_1 + 0x11f0) = iVar10;
      iVar13 = *(int *)(param_1 + 0x1204);
      iVar17 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar10 - iVar14) * (uint)!SBORROW4(iVar10,iVar14) +
                          ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar14)) >> 0x1f);
      *(int *)(param_1 + 0x11ec) = iVar30;
      iVar10 = (iVar16 - iVar13) * (uint)!SBORROW4(iVar16,iVar13) +
               ((iVar16 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar16,iVar13);
      iVar30 = (iVar14 + iVar17) * (uint)!SCARRY4(iVar14,iVar17) +
               ((iVar14 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar14,iVar17);
      *(int *)(param_1 + 0x11f4) = iVar30;
      iVar17 = (int)((longlong)*(int *)(param_1 + 0x11cc) * (longlong)iVar10 >> 0x1f);
      iVar31 = *piVar24;
      iVar11 = (int)((longlong)*(int *)(param_1 + 0x11d0) * (longlong)iVar10 >> 0x1f);
      iVar10 = (iVar31 - iVar16) * (uint)!SBORROW4(iVar31,iVar16) +
               ((iVar31 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar31,iVar16);
      _DAT_11902db4 =
           (iVar17 + iVar11) * (uint)!SCARRY4(iVar17,iVar11) +
           ((iVar17 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar17,iVar11);
      iVar11 = *(int *)(param_1 + 0x1208);
      iVar10 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((_DAT_11902db4 + iVar10) * (uint)!SCARRY4(_DAT_11902db4,iVar10) +
                          ((_DAT_11902db4 < 0) + 0x7fffffff) * (uint)SCARRY4(_DAT_11902db4,iVar10))
                    >> 0x1f);
      iVar10 = (iVar16 + iVar10) * (uint)!SCARRY4(iVar16,iVar10) +
               ((iVar16 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar16,iVar10);
      iVar31 = *(int *)(param_1 + 0x120c);
      iVar17 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar10 - iVar13) * (uint)!SBORROW4(iVar10,iVar13) +
                          ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar13)) >> 0x1f);
      iVar17 = (iVar13 + iVar17) * (uint)!SCARRY4(iVar13,iVar17) +
               ((iVar13 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar13,iVar17);
      *(int *)(param_1 + 0x1200) = iVar10;
      iVar10 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar17 - iVar11) * (uint)!SBORROW4(iVar17,iVar11) +
                          ((iVar17 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar17,iVar11)) >> 0x1f);
      iVar10 = (iVar11 + iVar10) * (uint)!SCARRY4(iVar11,iVar10) +
               ((iVar11 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar11,iVar10);
      *(int *)(param_1 + 0x1204) = iVar17;
      iVar29 = (int)((longlong)iVar29 *
                     (longlong)
                     (int)((iVar10 - iVar31) * (uint)!SBORROW4(iVar10,iVar31) +
                          ((iVar10 < 0) + 0x7fffffff) * (uint)SBORROW4(iVar10,iVar31)) >> 0x1f);
      *(uint *)(param_1 + 0x120c) =
           (iVar31 + iVar29) * (uint)!SCARRY4(iVar31,iVar29) +
           ((iVar31 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar31,iVar29);
      *(int *)(param_1 + 0x1208) = iVar10;
      *piVar20 = iVar30;
      piVar20[0x10] = *(int *)(param_1 + 0x120c);
    } while ((iVar12 != 0) &&
            (iVar12 = iVar12 + -1, piVar20 = piVar20 + 1, piVar24 = piVar24 + 1, iVar12 != 0));
    *(undefined4 *)(param_1 + 0x1244) = *(undefined4 *)(param_1 + 0x124c);
    piVar20 = *(int **)(param_1 + 0xfd8);
  }
  piVar21 = (int *)(param_1 + 0x106c);
  iVar29 = *(int *)(param_1 + 0xd0);
  iVar12 = -iVar29;
  iVar30 = 0x10;
  piVar24 = piVar21;
  do {
    iVar10 = (int)((longlong)(*piVar20 << 1) * (longlong)piVar24[-0x3b5] >> 0x1f);
    *piVar24 = iVar10;
    piVar24[0x10] = (int)((longlong)(piVar20[0x10] << 1) * (longlong)piVar24[-0x3b5] >> 0x1f);
    if (iVar29 < iVar10) {
      *piVar24 = iVar29;
      iVar10 = iVar29;
    }
    if (iVar10 < iVar12) {
      *piVar24 = iVar12;
    }
    iVar10 = piVar24[0x10];
    if (iVar29 < piVar24[0x10]) {
      piVar24[0x10] = iVar29;
      iVar10 = iVar29;
    }
    if (iVar10 < iVar12) {
      piVar24[0x10] = iVar12;
    }
  } while ((iVar30 != 0) &&
          (iVar30 = iVar30 + -1, piVar20 = piVar20 + 1, piVar24 = piVar24 + 1, iVar30 != 0));
  if (*(char *)(param_1 + 0xfe0) != '\0') {
    rom_vec_0401ec90(DAT_11902b4c + 0x20,p1,p1,0x10);
    rom_vec_0401ec90(DAT_11902b4c + 0x30,p0,p0,0x10);
  }
  rom_vec_0401ed14(p1,param_1 + 0x1dc,param_1 + 0xfec,0x10);
  rom_vec_0401ed14(p0,param_1 + 0x1dc,param_1 + 0x102c,0x10);
  piVar20 = (int *)(param_1 + 0xfec);
  if (uVar9 != 0) {
    uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0xfec;
    if (uVar9 <= uVar3) {
      uVar3 = uVar3 - uVar9;
    }
    piVar20 = (int *)(in_B0 + (int)uVar3);
  }
  iVar12 = 0x10;
  do {
    piVar24 = piVar20 + 0x20;
    if (uVar9 != 0) {
      uVar3 = (ZEXT48(piVar20) - (ulonglong)in_B0) + 0x80;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar24 = (int *)(in_B0 + (int)uVar3);
    }
    iVar29 = *piVar20;
    piVar20 = piVar24 + -0x20;
    if (uVar9 != 0) {
      lVar4 = (ZEXT48(piVar24) - (ulonglong)in_B0) + -0x80;
      if (lVar4 < 0) {
        lVar4 = lVar4 + (ulonglong)uVar9;
      }
      piVar20 = (int *)(in_B0 + (int)lVar4);
    }
    iVar30 = *piVar24;
    *piVar20 = (iVar29 + iVar30) * (uint)!SCARRY4(iVar29,iVar30) +
               ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar30);
    piVar24 = piVar20 + 0x10;
    if (uVar9 != 0) {
      uVar3 = (ZEXT48(piVar20) - (ulonglong)in_B0) + 0x40;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar24 = (int *)(in_B0 + (int)uVar3);
    }
    piVar20 = piVar24 + 0x20;
    if (uVar9 != 0) {
      uVar3 = (ZEXT48(piVar24) - (ulonglong)in_B0) + 0x80;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      piVar20 = (int *)(in_B0 + (int)uVar3);
    }
    iVar29 = *piVar24;
    piVar24 = piVar20 + -0x20;
    if (uVar9 != 0) {
      lVar4 = (ZEXT48(piVar20) - (ulonglong)in_B0) + -0x80;
      if (lVar4 < 0) {
        lVar4 = lVar4 + (ulonglong)uVar9;
      }
      piVar24 = (int *)(in_B0 + (int)lVar4);
    }
    iVar30 = *piVar20;
    *piVar24 = (iVar29 + iVar30) * (uint)!SCARRY4(iVar29,iVar30) +
               ((iVar29 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar29,iVar30);
    piVar20 = piVar24 + -0xf;
    if (uVar9 != 0) {
      lVar4 = (ZEXT48(piVar24) - (ulonglong)in_B0) + -0x3c;
      if (lVar4 < 0) {
        lVar4 = lVar4 + (ulonglong)uVar9;
      }
      piVar20 = (int *)(in_B0 + (int)lVar4);
    }
  } while ((iVar12 != 0) && (iVar12 = iVar12 + -1, iVar12 != 0));
  *(int **)(param_1 + 0xfdc) = piVar21;
  if (*(char *)(param_1 + 0xfe1) != '\0') {
    (**(code **)(*DAT_11902b4c + 8))(DAT_11902b4c,param_1 + 0xfec);
    piVar20 = (int *)(param_1 + 0x114c);
    if (uVar28 != 0) {
      uVar3 = ((ulonglong)param_1 - (ulonglong)in_B1) + 0x114c;
      if (uVar28 <= uVar3) {
        uVar3 = uVar3 - uVar28;
      }
      piVar20 = (int *)(in_B1 + (int)uVar3);
    }
    iVar12 = 0;
    iVar29 = 0x10;
    piVar24 = DAT_11902b4c;
    piVar26 = piVar20;
    do {
      piVar25 = (int *)(*(int *)(param_1 + 0xfdc) + iVar12);
      piVar23 = piVar26 + 1;
      if (uVar28 != 0) {
        uVar3 = (ZEXT48(piVar26) - (ulonglong)in_B1) + 4;
        if (uVar28 <= uVar3) {
          uVar3 = uVar3 - uVar28;
        }
        piVar23 = (int *)(in_B1 + (int)uVar3);
      }
      iVar10 = *piVar25;
      iVar30 = (int)((longlong)*(int *)((int)piVar24 + iVar12 + 0x80) * (longlong)*piVar26 >> 0x1f);
      *piVar25 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
                 ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
      piVar24 = DAT_11902b4c;
      piVar26 = piVar20 + 1;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(piVar20) - (ulonglong)in_B0) + 4;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        piVar26 = (int *)(in_B0 + (int)uVar3);
      }
      piVar25 = (int *)(*(int *)(param_1 + 0xfdc) + 0x40 + iVar12);
      iVar10 = *piVar25;
      iVar30 = (int)((longlong)*(int *)((int)DAT_11902b4c + iVar12 + 0xc0) * (longlong)*piVar20 >>
                    0x1f);
      *piVar25 = (iVar30 + iVar10) * (uint)!SCARRY4(iVar30,iVar10) +
                 ((iVar30 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar30,iVar10);
      iVar12 = iVar12 + 4;
    } while ((iVar29 != 0) &&
            (iVar29 = iVar29 + -1, piVar20 = piVar26, piVar26 = piVar23, iVar29 != 0));
  }
  puVar27 = &DAT_00001030 + param_1;
  rom_vec_0401ed14(*(undefined4 *)(param_1 + 0xfdc),param_1 + 0x130,0x10);
  rom_vec_0401ed14(*(int *)(param_1 + 0xfdc) + 0x40,param_1 + 0x130,0x10);
  iVar29 = DAT_11902b60;
  iVar30 = *(int *)(param_1 + 0xd0);
  iVar12 = -iVar30;
  puVar2 = (uint *)(param_1 + 0x234);
  if (uVar9 != 0) {
    uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x234;
    if (uVar9 <= uVar3) {
      uVar3 = uVar3 - uVar9;
    }
    puVar2 = (uint *)(in_B0 + (int)uVar3);
  }
  iVar17 = *(int *)(param_1 + 0x50);
  iVar10 = *(int *)(param_1 + 0x1d8);
  iVar11 = 0x10;
  piVar20 = *(int **)(param_1 + 0xfdc);
  piVar24 = piVar21;
  piVar26 = p0;
  do {
    iVar13 = (int)((longlong)piVar26[-0x10] * (longlong)iVar10 >> 0x1f);
    iVar31 = *piVar20;
    iVar13 = (iVar13 + iVar31) * (uint)!SCARRY4(iVar13,iVar31) +
             ((iVar13 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar13,iVar31);
    iVar31 = (int)((longlong)*piVar26 * (longlong)iVar10 >> 0x1f);
    *piVar24 = iVar13;
    piVar24 = piVar24 + 1;
    iVar14 = piVar20[0x10];
    piVar26[0x1a8] =
         (iVar31 + iVar14) * (uint)!SCARRY4(iVar31,iVar14) +
         ((iVar31 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar31,iVar14);
    if (iVar30 < iVar13) {
      *(int *)(puVar27 + 0x3c) = iVar30;
      iVar13 = iVar30;
    }
    if (iVar13 < iVar12) {
      *(int *)(puVar27 + 0x3c) = iVar12;
    }
    iVar13 = piVar26[0x1a8];
    if (iVar30 < piVar26[0x1a8]) {
      piVar26[0x1a8] = iVar30;
      iVar13 = iVar30;
    }
    if (iVar13 < iVar12) {
      piVar26[0x1a8] = iVar12;
    }
    if (iVar17 == 5) {
      iVar13 = (int)((longlong)*piVar20 * (longlong)iVar29 >> 0x1f);
      iVar31 = (int)((longlong)piVar20[0x10] * (longlong)iVar29 >> 0x1f);
      piVar26[0x198] =
           (iVar13 + iVar31) * (uint)!SCARRY4(iVar13,iVar31) +
           ((iVar13 < 0) + 0x7fffffff) * (uint)SCARRY4(iVar13,iVar31);
      piVar26[0x1a8] = 0;
    }
    uVar28 = *puVar2 + 1;
    if (86400000 < *puVar2 + 1) {
      uVar28 = 0;
    }
    *puVar2 = uVar28;
    puVar27 = puVar27 + 4;
  } while ((iVar11 != 0) &&
          (iVar11 = iVar11 + -1, piVar20 = piVar20 + 1, piVar26 = piVar26 + 1, iVar11 != 0));
  if (*(char *)(param_1 + 0x91) != *(char *)(param_1 + 0x90)) {
    rom_vec_0401eb70(*(undefined4 *)(param_1 + 0x94),piVar21,0x10);
    rom_vec_0401eb70(*(undefined4 *)(param_1 + 0x94),param_1 + 0x10ac,0x10);
    rom_vec_0401eb70(p1,*(undefined4 *)(param_1 + 0x94),p1,0x10);
    rom_vec_0401eb70(p0,*(undefined4 *)(param_1 + 0x94),p0,0x10);
  }
  DAT_11902b81 = DAT_11902b80 - 1 & 0xf;
  if (*(int *)(param_1 + 0x1100) != 0) {
    if (*(int *)(param_1 + 0x1100) == 1) {
      puVar22 = (undefined4 *)(param_1 + 0x10ac);
      if (uVar9 != 0) {
        uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x10ac;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        puVar22 = (undefined4 *)(in_B0 + (int)uVar3);
      }
      puVar18 = &DAT_11800590 + (uint)DAT_11902b81 * 0x20;
      iVar12 = 0x10;
      do {
        puVar19 = puVar22 + -0x10;
        if (uVar9 != 0) {
          lVar4 = (ZEXT48(puVar22) - (ulonglong)in_B0) + -0x40;
          if (lVar4 < 0) {
            lVar4 = lVar4 + (ulonglong)uVar9;
          }
          puVar19 = (undefined4 *)(in_B0 + (int)lVar4);
        }
        *puVar18 = *puVar22;
        puVar22 = puVar19 + 0x11;
        if (uVar9 != 0) {
          uVar3 = (ZEXT48(puVar19) - (ulonglong)in_B0) + 0x44;
          if (uVar9 <= uVar3) {
            uVar3 = uVar3 - uVar9;
          }
          puVar22 = (undefined4 *)(in_B0 + (int)uVar3);
        }
        puVar18[1] = *puVar19;
        puVar18 = puVar18 + 2;
      } while ((iVar12 != 0) && (iVar12 = iVar12 + -1, iVar12 != 0));
    }
    DAT_11902b80 = DAT_11902b80 + 1 & 0xf;
    return;
  }
  if (*(char *)(param_1 + 0x10f4) == '\x01') {
    puVar22 = (undefined4 *)(param_1 + 0x10ac);
    if (uVar9 != 0) {
      uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x10ac;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      puVar22 = (undefined4 *)(in_B0 + (int)uVar3);
    }
    puVar18 = &DAT_11800590 + (uint)DAT_11902b81 * 0x20;
    iVar12 = 0x10;
    do {
      puVar19 = puVar22 + -0x10;
      if (uVar9 != 0) {
        lVar4 = (ZEXT48(puVar22) - (ulonglong)in_B0) + -0x40;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar9;
        }
        puVar19 = (undefined4 *)(in_B0 + (int)lVar4);
      }
      *puVar18 = *puVar22;
      puVar22 = puVar19 + 0x11;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(puVar19) - (ulonglong)in_B0) + 0x44;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        puVar22 = (undefined4 *)(in_B0 + (int)uVar3);
      }
      puVar18[1] = *puVar19;
      puVar18 = puVar18 + 2;
    } while ((iVar12 != 0) && (iVar12 = iVar12 + -1, iVar12 != 0));
    DAT_11902b80 = DAT_11902b80 + 1 & 0xf;
    return;
  }
  puVar22 = &DAT_11800590 + (uint)DAT_11902b81 * 0x20;
  if (*(int *)(param_1 + 0x110c) != 1) {
    puVar18 = (undefined4 *)(param_1 + 0x10ac);
    if (uVar9 != 0) {
      uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x10ac;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      puVar18 = (undefined4 *)(in_B0 + (int)uVar3);
    }
    iVar12 = 0x10;
    do {
      puVar19 = puVar18 + -0x10;
      if (uVar9 != 0) {
        lVar4 = (ZEXT48(puVar18) - (ulonglong)in_B0) + -0x40;
        if (lVar4 < 0) {
          lVar4 = lVar4 + (ulonglong)uVar9;
        }
        puVar19 = (undefined4 *)(in_B0 + (int)lVar4);
      }
      *puVar22 = *puVar18;
      puVar18 = puVar19 + 0x11;
      if (uVar9 != 0) {
        uVar3 = (ZEXT48(puVar19) - (ulonglong)in_B0) + 0x44;
        if (uVar9 <= uVar3) {
          uVar3 = uVar3 - uVar9;
        }
        puVar18 = (undefined4 *)(in_B0 + (int)uVar3);
      }
      puVar22[1] = *puVar19;
      puVar22 = puVar22 + 2;
    } while ((iVar12 != 0) && (iVar12 = iVar12 + -1, iVar12 != 0));
    DAT_11902b80 = DAT_11902b80 + 1 & 0xf;
    return;
  }
  puVar18 = (undefined4 *)(param_1 + 0x10ac);
  if (uVar9 != 0) {
    uVar3 = ((ulonglong)param_1 - (ulonglong)in_B0) + 0x10ac;
    if (uVar9 <= uVar3) {
      uVar3 = uVar3 - uVar9;
    }
    puVar18 = (undefined4 *)(in_B0 + (int)uVar3);
  }
  iVar12 = 0x10;
  do {
    puVar19 = puVar18 + -0x10;
    if (uVar9 != 0) {
      lVar4 = (ZEXT48(puVar18) - (ulonglong)in_B0) + -0x40;
      if (lVar4 < 0) {
        lVar4 = lVar4 + (ulonglong)uVar9;
      }
      puVar19 = (undefined4 *)(in_B0 + (int)lVar4);
    }
    *puVar22 = *puVar18;
    puVar18 = puVar19 + 0x11;
    if (uVar9 != 0) {
      uVar3 = (ZEXT48(puVar19) - (ulonglong)in_B0) + 0x44;
      if (uVar9 <= uVar3) {
        uVar3 = uVar3 - uVar9;
      }
      puVar18 = (undefined4 *)(in_B0 + (int)uVar3);
    }
    puVar22[1] = *puVar19;
    puVar22 = puVar22 + 2;
  } while ((iVar12 != 0) && (iVar12 = iVar12 + -1, iVar12 != 0));
  DAT_11902b80 = DAT_11902b80 + 1 & 0xf;
  return;
}



